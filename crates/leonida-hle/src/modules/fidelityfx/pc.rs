//! `LEONIDA_FSR_DLL`: the title's upscaler contexts made by AMD's PC
//! FidelityFX DLL (`leonida_gpu::streamline::fsr_dll`) instead of its own.
//! Off by default; the opt-in amd profile sets it. Left aside when DLSS
//! takes the upscalings.
//!
//! The title's FidelityFX calls come here (directly, or through the ones in
//! front of them for frame generation). An upscaler context is asked of the
//! PC DLL first, with the host device in its backend description; if the
//! DLL does not make it, the title's own DLL does, and every later call on
//! that context goes there as before. Calls on contexts the PC DLL made go
//! to it: a dispatch is copied and recorded at its place in the title's
//! list with the host list and the host textures behind the title's
//! ([`fsr_dll::record`]), and the jitter phase count is answered here.
//!
//! Ported from PastiiJay/klbf-lab 9ed14dd by PastiiJay2 and fa0cfe7 and
//! ed4d38b by PastiiJay (`VICTORY_FSR_DLL`); the description layouts are
//! the FidelityFX SDK's API (MIT).

use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use leonida_gpu::object::Object;
use leonida_gpu::streamline::{self, fsr_dll, plan};

use super::{CREATE_UPSCALE, Call, Create, DISPATCH_UPSCALE, Destroy, DispatchUpscale, Header, OK};
use super::{PARAMETER, Resource};

const ERROR: u32 = 1;

// Description types (`ffx_api.h`, `ffx_api_dx12.h`, `ffx_upscale.h`).
const VERSION_OVERRIDE: u64 = 0x1;
const CREATE_BACKEND_DX12: u64 = 0x2;
const QUERY_PROVIDER_VERSION: u64 = 0x5;
const QUERY_JITTER_PHASE_COUNT: u64 = 0x1_0004;
/// 0x1_0002 is a query's type (klbf-lab fa0cfe7).
const DISPATCH_REACTIVE_MASK: u64 = 0x1_0006;

// `FfxApiResourceState`.
const STATE_UNORDERED_ACCESS: u32 = 1 << 1;
const STATE_PIXEL_COMPUTE_READ: u32 = (1 << 2) | (1 << 3);

/// The title's own functions, by `super::NAMES`.
static TITLE: [AtomicUsize; 5] = [const { AtomicUsize::new(0) }; 5];

/// The contexts the PC DLL made.
static CONTEXTS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// Whether the title's FidelityFX calls come here: `LEONIDA_FSR_DLL` set,
/// DLSS not upscaling, and the PC DLL loaded.
pub(super) fn redirecting() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if !fsr_dll::asked() {
            return false;
        }
        if streamline::upscaling() {
            tracing::info!("LEONIDA_FSR_DLL is left aside: DLSS takes the title's upscalings");
            return false;
        }
        fsr_dll::api().is_some()
    })
}

/// Keeps the title's function `i` for the contexts its own DLL makes.
pub(super) fn keep(i: usize, title: usize) {
    TITLE[i].store(title, Relaxed);
}

/// The functions here, by `super::NAMES`.
pub(super) fn functions() -> [usize; 5] {
    [
        ffxCreateContext as *const () as usize,
        ffxDestroyContext as *const () as usize,
        ffxConfigure as *const () as usize,
        ffxQuery as *const () as usize,
        ffxDispatch as *const () as usize,
    ]
}

fn title(i: usize) -> Option<*const ()> {
    let address = TITLE[i].load(Relaxed);
    (address != 0).then_some(address as *const ())
}

fn contexts() -> std::sync::MutexGuard<'static, Vec<usize>> {
    CONTEXTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The context's handle, if the PC DLL made it.
fn pc_context(context: *mut *mut c_void) -> Option<usize> {
    if context.is_null() {
        return None;
    }
    // SAFETY: the title passes its context.
    let handle = unsafe { *context } as usize;
    contexts().contains(&handle).then_some(handle)
}

/// Words of title memory changed for one call, put back after it.
#[derive(Default)]
struct Patches(Vec<(*mut usize, usize)>);

impl Patches {
    /// Sets the word at `at` to `new`; nothing if `at` is not aligned.
    ///
    /// # Safety
    /// `at` is a writable word of a description the title passed.
    unsafe fn set(&mut self, at: *mut usize, new: usize) {
        if !at.is_aligned() {
            return;
        }
        // SAFETY: as the caller says, and aligned.
        unsafe {
            self.0.push((at, at.read()));
            at.write(new);
        }
    }
}

impl Drop for Patches {
    fn drop(&mut self) {
        for &(at, old) in self.0.iter().rev() {
            // SAFETY: written by `set` for the same call.
            unsafe { at.write(old) };
        }
    }
}

/// `ffxCreateContext`: an upscaler context of the PC DLL, with the host
/// device in the backend description (one is added if the title sends
/// none), without the title's version override (it names a provider of
/// the console build) or its allocation callbacks; else the title's own.
extern "C" fn ffxCreateContext(
    context: *mut *mut c_void,
    desc: *mut Header,
    memory: *const c_void,
) -> u32 {
    let own = || match title(0) {
        // SAFETY: the title's own function, with its arguments.
        Some(f) => unsafe { std::mem::transmute::<*const (), Create>(f)(context, desc, memory) },
        None => PARAMETER,
    };
    // SAFETY: the title passes a chain of descriptions.
    let upscaler = !desc.is_null() && unsafe { (*desc).kind } == CREATE_UPSCALE;
    let (true, false, Some(api), Some(device)) =
        (upscaler, context.is_null(), fsr_dll::api(), fsr_dll::host_device())
    else {
        return own();
    };
    let mut backend = [CREATE_BACKEND_DX12 as usize, 0, device as usize];
    let code = {
        let mut patches = Patches::default();
        let mut has_backend = false;
        let mut previous: *mut Header = std::ptr::null_mut();
        let mut last = desc;
        let mut node = desc;
        for _ in 0..32 {
            if node.is_null() {
                break;
            }
            // SAFETY: a title description: type, then the next one; its
            // words patched for the call only.
            unsafe {
                let Header { kind, next } = node.read();
                if kind == CREATE_BACKEND_DX12 {
                    has_backend = true;
                    patches.set(node.cast::<usize>().add(2), device as usize);
                }
                if kind == VERSION_OVERRIDE && !previous.is_null() {
                    patches.set((&raw mut (*previous).next).cast(), next as usize);
                } else {
                    previous = node;
                }
                last = node;
                node = next;
            }
        }
        if !has_backend {
            // SAFETY: the last description's next word; `backend` lives
            // through the call.
            unsafe { patches.set((&raw mut (*last).next).cast(), backend.as_mut_ptr() as usize) };
        }
        // SAFETY: the PC DLL's export, with the title's descriptions as
        // patched above.
        unsafe { (api.create)(context, desc.cast(), std::ptr::null()) }
    };
    if code != OK {
        once!(
            warn,
            code,
            "LEONIDA_FSR_DLL: the PC DLL did not make the title's upscaler; the title's own does"
        );
        return own();
    }
    // SAFETY: the context was made.
    let handle = unsafe { *context } as usize;
    contexts().push(handle);
    let provider = provider(api, context);
    once!(
        info,
        provider = provider.as_deref().unwrap_or("unknown"),
        "LEONIDA_FSR_DLL: the title's upscaler is the PC DLL's"
    );
    OK
}

/// The name of the provider the PC DLL picked for `context`
/// (`ffxQueryGetProviderVersion`; FSR 3.1 outside RDNA 4, klbf-lab ed4d38b).
fn provider(api: &fsr_dll::Api, context: *mut *mut c_void) -> Option<String> {
    #[repr(C)]
    struct ProviderVersion {
        header: Header,
        id: u64,
        name: *const c_char,
    }
    let header = Header { kind: QUERY_PROVIDER_VERSION, next: std::ptr::null_mut() };
    let mut q = ProviderVersion { header, id: 0, name: std::ptr::null() };
    // SAFETY: the PC DLL's export, with a description of ours.
    let code = unsafe { (api.query)(context, (&raw mut q).cast()) };
    if code != OK || q.name.is_null() {
        return None;
    }
    // SAFETY: a NUL-terminated name the DLL keeps.
    Some(unsafe { std::ffi::CStr::from_ptr(q.name) }.to_string_lossy().into_owned())
}

extern "C" fn ffxDestroyContext(context: *mut *mut c_void, memory: *const c_void) -> u32 {
    let (Some(handle), Some(api)) = (pc_context(context), fsr_dll::api()) else {
        return match title(1) {
            // SAFETY: the title's own function, with its arguments.
            Some(f) => unsafe { std::mem::transmute::<*const (), Destroy>(f)(context, memory) },
            None => PARAMETER,
        };
    };
    contexts().retain(|&h| h != handle);
    // What the title sent may still use the context's resources.
    fsr_dll::before_destroy();
    // SAFETY: the PC DLL's export, with a context it made.
    unsafe { (api.destroy)(context, std::ptr::null()) }
}

/// `f` on the PC DLL for its contexts, else the title's function `i`.
fn route(
    i: usize,
    context: *mut *mut c_void,
    desc: *mut Header,
    f: fn(&fsr_dll::Api) -> fsr_dll::Call,
) -> u32 {
    match (pc_context(context), fsr_dll::api()) {
        // SAFETY: the PC DLL's export, with a context it made.
        (Some(_), Some(api)) => unsafe { f(api)(context, desc.cast()) },
        _ => match title(i) {
            // SAFETY: the title's own function, with its arguments.
            Some(own) => unsafe { std::mem::transmute::<*const (), Call>(own)(context, desc) },
            None => PARAMETER,
        },
    }
}

extern "C" fn ffxConfigure(context: *mut *mut c_void, desc: *mut Header) -> u32 {
    route(2, context, desc, |api| api.configure)
}

/// `ffxQueryDescUpscaleGetJitterPhaseCount`.
#[repr(C)]
struct JitterPhaseCount {
    header: Header,
    render_width: u32,
    display_width: u32,
    out: *mut i32,
}

/// The jitter phase count is answered here for the PC DLL's contexts, with
/// AMD's formula: the title divides by it (+0x28f03e8), and the PC DLL's
/// answer came back 0 at a render scale of 0.5 (klbf-lab fa0cfe7).
extern "C" fn ffxQuery(context: *mut *mut c_void, desc: *mut Header) -> u32 {
    // SAFETY: the title passes a description: its type first.
    let jitter = !desc.is_null() && unsafe { (*desc).kind } == QUERY_JITTER_PHASE_COUNT;
    if jitter && pc_context(context).is_some() {
        // SAFETY: a jitter phase count query, by its type.
        let q = unsafe { desc.cast::<JitterPhaseCount>().read() };
        if q.out.is_null() {
            return PARAMETER;
        }
        let count = jitter_phase_count(q.render_width, q.display_width);
        // SAFETY: where the title asked for the answer.
        unsafe { q.out.write_unaligned(count) };
        once!(
            info,
            render = q.render_width,
            display = q.display_width,
            count,
            "FidelityFX: jitter phase count answered here"
        );
        return OK;
    }
    route(3, context, desc, |api| api.query)
}

/// AMD's jitter phase count (`ffxFsr3GetJitterPhaseCount`): 8 x (display /
/// render)^2, never 0.
fn jitter_phase_count(render: u32, display: u32) -> i32 {
    if render == 0 {
        return 8;
    }
    let ratio = display as f32 / render as f32;
    ((8.0 * ratio * ratio) as i32).max(1)
}

/// `ffxDispatchDescUpscaleGenerateReactiveMask`: the command list, opaque
/// colour, colour before upscaling, the mask written; sizes and factors.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct ReactiveMask {
    header: Header,
    list: *mut c_void,
    resources: [Resource; 3],
    render_size: [u32; 2],
    scale: f32,
    cutoff_threshold: f32,
    binary_value: f32,
    flags: u32,
}

const _: () = assert!(size_of::<ReactiveMask>() == 0xc0);

/// A dispatch description the PC DLL records from the host's objects.
trait Dispatch: Copy + 'static {
    /// The resource the dispatch writes.
    const OUTPUT: usize;
    fn parts(&mut self) -> (&mut Header, &mut *mut c_void, &mut [Resource]);
}

impl Dispatch for DispatchUpscale {
    const OUTPUT: usize = 6;
    fn parts(&mut self) -> (&mut Header, &mut *mut c_void, &mut [Resource]) {
        (&mut self.header, &mut self.list, &mut self.resources)
    }
}

impl Dispatch for ReactiveMask {
    const OUTPUT: usize = 2;
    fn parts(&mut self) -> (&mut Header, &mut *mut c_void, &mut [Resource]) {
        (&mut self.header, &mut self.list, &mut self.resources)
    }
}

/// A copy of a dispatch description, recorded later on the thread that
/// records the title's list.
struct Sent<D>(D);

// SAFETY: plain addresses of the title's objects and the PC DLL's context,
// used once, by the thread that records the list the title named.
unsafe impl<D> Send for Sent<D> {}

impl<D> Sent<D> {
    fn take(self) -> D {
        self.0
    }
}

/// The host state an input or the output is put in, and the state the PC
/// DLL is told (`FfxApiResourceState`), as DLSS is given them.
fn states(ffx: u32, write: bool) -> (u32, u32) {
    if write {
        return (plan::output_state(ffx), STATE_UNORDERED_ACCESS);
    }
    let host = plan::input_state(ffx);
    (host, if plan::host_state(ffx) == Some(host) { ffx } else { STATE_PIXEL_COMPUTE_READ })
}

extern "C" fn ffxDispatch(context: *mut *mut c_void, desc: *mut Header) -> u32 {
    let (Some(handle), Some(api), false) = (pc_context(context), fsr_dll::api(), desc.is_null())
    else {
        return route(4, context, desc, |api| api.dispatch);
    };
    // SAFETY: a description: its type first.
    match unsafe { (*desc).kind } {
        // SAFETY: an upscaling, by its type.
        DISPATCH_UPSCALE => record(api, handle, unsafe { desc.cast::<DispatchUpscale>().read() }),
        DISPATCH_REACTIVE_MASK => {
            // SAFETY: a reactive mask, by its type.
            record(api, handle, unsafe { desc.cast::<ReactiveMask>().read() })
        }
        // SAFETY: the PC DLL's export, with a context it made.
        _ => unsafe { (api.dispatch)(context, desc.cast()) },
    }
}

/// Records dispatch `d` on context `handle` at its place in the title's list.
fn record<D: Dispatch>(api: &'static fsr_dll::Api, handle: usize, mut d: D) -> u32 {
    let (header, list, resources) = d.parts();
    if !header.next.is_null() {
        once!(
            info,
            kind = format_args!("{:#x}", header.kind),
            "LEONIDA_FSR_DLL: descriptions chained to a dispatch are not passed"
        );
        header.next = std::ptr::null_mut();
    }
    let list = (*list).cast::<Object>().cast_const();
    let inputs: Vec<fsr_dll::Input> = resources
        .iter_mut()
        .enumerate()
        .map(|(i, r)| {
            let write = i == D::OUTPUT;
            let (state, told) = states(r.state, write);
            r.state = told;
            fsr_dll::Input { resource: r.resource.cast::<Object>().cast_const(), state, write }
        })
        .collect();
    let sent = Sent(d);
    let work: fsr_dll::Work = Box::new(move |host_list, hosts| {
        let mut d = sent.take();
        let (_, list, resources) = d.parts();
        *list = host_list;
        for (r, &host) in resources.iter_mut().zip(hosts) {
            r.resource = host;
        }
        let mut context = handle as *mut c_void;
        // SAFETY: the PC DLL's export, with a context it made and a
        // description of ours naming host objects that live through the call.
        let code = unsafe { (api.dispatch)(&mut context, (&raw mut d).cast()) };
        if code != OK {
            once!(warn, code, "LEONIDA_FSR_DLL: the PC DLL refused a dispatch");
        }
        // It may have bound its own state either way.
        true
    });
    if fsr_dll::record(list, &inputs, work) {
        OK
    } else {
        once!(warn, "LEONIDA_FSR_DLL: a dispatch on a list that records nowhere was skipped");
        ERROR
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    #[test]
    fn the_jitter_phase_count_is_never_zero() {
        assert_eq!(jitter_phase_count(1920, 3840), 32, "scale 0.5");
        assert_eq!(jitter_phase_count(960, 1920), 32, "Series S at 0.5, where the PC DLL said 0");
        assert_eq!(jitter_phase_count(1706, 2560), 18, "quality, 1440p");
        assert_eq!(jitter_phase_count(2560, 2560), 8, "native");
        assert_eq!(jitter_phase_count(0, 2560), 8);
        assert_eq!(jitter_phase_count(4000, 100), 1);
    }

    #[test]
    fn the_reactive_mask_lays_out_as_the_sdk() {
        assert_eq!(offset_of!(ReactiveMask, list), 0x10);
        assert_eq!(offset_of!(ReactiveMask, resources), 0x18);
        assert_eq!(offset_of!(ReactiveMask, render_size), 0xa8);
        assert_eq!(offset_of!(ReactiveMask, flags), 0xbc);
        assert_eq!(offset_of!(JitterPhaseCount, out), 0x18);
    }

    /// Textures go in the states DLSS is given; the DLL is told the same.
    #[test]
    fn the_dll_is_told_the_state_a_texture_is_in() {
        assert_eq!(states(0xc, false), (0xc0, 0xc), "the title's colour");
        assert_eq!(states(0x4, false), (0x40, 0x4), "compute read");
        assert_eq!(states(0x10, false), (0xc0, 0xc), "copy source is read as a shader resource");
        assert_eq!(states(0x1, false), (0xc0, 0xc), "common");
        assert_eq!(states(0x100, true), (0x8, 0x2), "the output is written as unordered access");
    }

    static ASKED: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn title_query(_: *mut *mut c_void, _: *mut Header) -> u32 {
        ASKED.fetch_add(1, Relaxed);
        7
    }

    /// A jitter phase count on the PC DLL's context is answered here; one on
    /// a context of the title's own goes to its DLL.
    #[test]
    fn queries_go_where_the_context_was_made() {
        keep(3, title_query as *const () as usize);
        let mut count = 0i32;
        let header = Header { kind: QUERY_JITTER_PHASE_COUNT, next: std::ptr::null_mut() };
        let (render_width, display_width) = (1920, 3840);
        let mut q = JitterPhaseCount { header, render_width, display_width, out: &raw mut count };
        let mut own = 0x7e57_0001usize as *mut c_void;
        assert_eq!(ffxQuery(&mut own, (&raw mut q).cast()), 7);
        assert_eq!((ASKED.load(Relaxed), count), (1, 0));
        let mut pc = 0x7e57_0002usize as *mut c_void;
        contexts().push(pc as usize);
        assert_eq!(ffxQuery(&mut pc, (&raw mut q).cast()), OK);
        assert_eq!((ASKED.load(Relaxed), count), (1, 32));
        contexts().retain(|&h| h != pc as usize);
        TITLE[3].store(0, Relaxed);
    }
}
