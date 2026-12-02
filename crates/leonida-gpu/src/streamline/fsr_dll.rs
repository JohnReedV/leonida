//! `LEONIDA_FSR_DLL`: AMD's PC FidelityFX upscaler takes the title's FidelityFX
//! upscaler (`leonida_hle`'s `fidelityfx` module forwards the calls). Off by
//! default; the opt-in amd profile sets it.
//!
//! - `LEONIDA_FSR_DLL=1`: `amd_fidelityfx_loader_dx12.dll` in the FidelityFX
//!   folder (`LEONIDA_FIDELITYFX_DIR`, as for FSR 3 frame generation).
//! - `LEONIDA_FSR_DLL=<path>`: that loader DLL, or that folder's.
//!
//! `amd_fidelityfx_upscaler_dx12.dll` must lie beside the loader. Both are the
//! player's own copies of AMD's signed DLLs (the FidelityFX SDK's signed
//! `bin`); nothing is downloaded. Each must carry AMD's valid signature, as
//! for frame generation, and is loaded from its own folder and System32 only.
//! Anything missing or refused leaves the title's own upscaler, with a
//! warning in the log.
//!
//! Here: the DLL's five functions, the host device, and the recording of a
//! dispatch at its place in a title list with the host textures behind the
//! title's ([`record`]).
//!
//! Ported from PastiiJay/klbf-lab 9ed14dd by PastiiJay2 (`VICTORY_FSR_DLL`).

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows::core::Interface;

use super::Library;
use crate::object::{Object, This};

const LOADER: &str = "amd_fidelityfx_loader_dx12.dll";
const UPSCALER: &str = "amd_fidelityfx_upscaler_dx12.dll";

/// `ffxCreateContext(context, description chain, allocation callbacks)`.
pub type Create = unsafe extern "C" fn(*mut *mut c_void, *mut c_void, *const c_void) -> u32;
/// `ffxDestroyContext(context, allocation callbacks)`.
pub type Destroy = unsafe extern "C" fn(*mut *mut c_void, *const c_void) -> u32;
/// `ffxConfigure`, `ffxQuery` and `ffxDispatch(context, description chain)`.
pub type Call = unsafe extern "C" fn(*mut *mut c_void, *mut c_void) -> u32;

/// The PC DLL's functions (`ffx_api.h`).
pub struct Api {
    pub create: Create,
    pub destroy: Destroy,
    pub configure: Call,
    pub query: Call,
    pub dispatch: Call,
    _loader: Library,
    _upscaler: Library,
}

/// The loader `LEONIDA_FSR_DLL` names, if it is set (and not `0`).
fn asked_path(value: Option<&str>, folder: impl FnOnce() -> PathBuf) -> Option<PathBuf> {
    match value.map(str::trim) {
        None | Some("" | "0") => None,
        Some("1") => Some(folder().join(LOADER)),
        Some(path) if Path::new(path).is_dir() => Some(Path::new(path).join(LOADER)),
        Some(path) => Some(PathBuf::from(path)),
    }
}

fn path() -> Option<PathBuf> {
    let value = std::env::var("LEONIDA_FSR_DLL").ok();
    asked_path(value.as_deref(), super::fsr::dir_from_env)
}

/// Whether `LEONIDA_FSR_DLL` asks for the PC upscaler.
pub fn asked() -> bool {
    path().is_some()
}

/// The PC DLL's functions, loaded on first use (signatures checked first);
/// `None` if not asked or not loaded (said once in the log).
pub fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| {
        let path = path()?;
        match load(&path) {
            Ok(api) => {
                tracing::info!(
                    loader = %path.display(),
                    "LEONIDA_FSR_DLL: AMD's PC FidelityFX upscaler loaded (signatures valid)"
                );
                Some(api)
            }
            Err(why) => {
                tracing::warn!(
                    loader = %path.display(),
                    "LEONIDA_FSR_DLL: {why}; the title's own upscaler is used"
                );
                None
            }
        }
    })
    .as_ref()
}

fn load(loader: &Path) -> Result<Api, String> {
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
        LoadLibraryExW,
    };
    let loader = std::path::absolute(loader).map_err(|e| e.to_string())?;
    let open = |path: &Path| -> Result<Library, String> {
        if !path.is_file() {
            return Err(format!("{} is missing", path.display()));
        }
        super::verify_signature(path, super::Signer::Amd)?;
        let file = super::wide(path);
        // Its own folder and System32 only, never the current folder.
        // SAFETY: a NUL-terminated full path.
        let module = unsafe {
            let search = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
            LoadLibraryExW(file.as_ptr(), std::ptr::null_mut(), search)
        };
        if module.is_null() {
            let error = std::io::Error::last_os_error();
            return Err(format!("{} did not load ({error})", path.display()));
        }
        Ok(Library(module))
    };
    // The effect first, by its full path: the loader then finds it in.
    let upscaler = open(&loader.with_file_name(UPSCALER))?;
    let library = open(&loader)?;
    let module = library.0;
    let find = |name: &std::ffi::CStr| {
        // SAFETY: a loaded module and a NUL-terminated name.
        unsafe { GetProcAddress(module, name.as_ptr().cast()) }
            .map(|f| f as *const c_void)
            .ok_or_else(|| format!("{LOADER} has no {}", name.to_string_lossy()))
    };
    macro_rules! get {
        ($name:literal, $t:ty) => {
            // SAFETY: the export of that name has the header's signature.
            unsafe { std::mem::transmute::<*const c_void, $t>(find($name)?) }
        };
    }
    Ok(Api {
        create: get!(c"ffxCreateContext", Create),
        destroy: get!(c"ffxDestroyContext", Destroy),
        configure: get!(c"ffxConfigure", Call),
        query: get!(c"ffxQuery", Call),
        dispatch: get!(c"ffxDispatch", Call),
        _loader: library,
        _upscaler: upscaler,
    })
}

/// Whether the PC DLL makes a 1920x1080 to 3840x2160 upscaler context on
/// the card the host will use (on a device made for it and let go): before
/// the title is made to take its FidelityFX path on Series X, where its own
/// upscaler takes no such size. From klbf-lab fd62f4e.
pub fn probe() -> Result<(), String> {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
    use windows::Win32::Graphics::Direct3D12::{D3D12CreateDevice, ID3D12Device};
    #[repr(C)]
    struct Header {
        kind: u64,
        next: *mut c_void,
    }
    #[repr(C)]
    struct Backend {
        header: Header,
        device: *mut c_void,
    }
    #[repr(C)]
    struct Upscale {
        header: Header,
        flags: u32,
        max_render: [u32; 2],
        max_output: [u32; 2],
        message: usize,
    }
    let api = api().ok_or("the PC DLL did not load (see the log)")?;
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: plain object creation, on the card the host device picks.
    unsafe {
        if let Some((adapter, _, _)) = leonida_shader::emit::host::hardware_adapter() {
            let _ = D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device);
        }
        if device.is_none() {
            D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device)
                .map_err(|e| e.to_string())?;
        }
    }
    let device = device.ok_or("no D3D12 device")?;
    let mut backend = Backend {
        header: Header { kind: 0x2, next: std::ptr::null_mut() },
        device: device.as_raw(),
    };
    let mut desc = Upscale {
        header: Header { kind: 0x1_0000, next: (&raw mut backend).cast() },
        flags: 0,
        max_render: [1920, 1080],
        max_output: [3840, 2160],
        message: 0,
    };
    let mut context: *mut c_void = std::ptr::null_mut();
    // SAFETY: the PC DLL's export, with descriptions of ours that outlive
    // the call.
    let code = unsafe { (api.create)(&mut context, (&raw mut desc).cast(), std::ptr::null()) };
    if code != 0 {
        return Err(format!("ffxCreateContext returned {code}"));
    }
    // SAFETY: the context just made; nothing of it was sent.
    unsafe { (api.destroy)(&mut context, std::ptr::null()) };
    Ok(())
}

/// The host `ID3D12Device` (no reference taken), if there is a host GPU.
pub fn host_device() -> Option<*mut c_void> {
    crate::host::host().map(|h| h.device.as_raw())
}

/// Whether `object` is the device the title made.
pub fn is_title_device(object: *const c_void) -> bool {
    std::ptr::eq(object, (&raw const crate::device::DEVICE).cast())
}

/// Sends what the title submitted and waits for it, before the PC DLL lets
/// go of a context whose work may still run.
pub fn before_destroy() {
    crate::external::finish_submitted();
}

/// A title texture a dispatch names: the host state it is to be in, and
/// whether the dispatch writes it. A null `resource` is an empty slot.
#[derive(Clone, Copy, Debug)]
pub struct Input {
    pub resource: *const Object,
    pub state: u32,
    pub write: bool,
}

/// Records a PC dispatch: given the host command list and the host
/// textures (null for empty slots), in [`record`]'s order; whether it ran
/// the dispatch (the title's bindings are then set again).
pub type Work = Box<dyn FnOnce(*mut c_void, &[*mut c_void]) -> bool + Send>;

/// Runs `work` at this place of title list `list` (now, or with
/// `LEONIDA_THIN=1` when the list's calls are translated): the inputs as a
/// compute shader's would be (aliased views, uploads of title-written
/// textures, depth twins), each in its state. Written textures count as
/// the host's afterwards. False if the list records nowhere; a texture that
/// cannot be had skips the dispatch, with a warning.
pub fn record(list: *const Object, inputs: &[Input], work: Work) -> bool {
    let inputs: Vec<(usize, u32, bool)> =
        inputs.iter().map(|i| (i.resource as usize, i.state, i.write)).collect();
    let external: crate::list::External = Box::new(move |host| {
        let mut kept = Vec::with_capacity(inputs.len());
        let mut raw = Vec::with_capacity(inputs.len());
        for &(resource, state, write) in &inputs {
            if resource == 0 {
                raw.push(std::ptr::null_mut());
                continue;
            }
            let this = resource as This;
            if !crate::resource::is_resource(this) {
                return skipped("a resource that is not one of the title's");
            }
            if !write && crate::external::prepare_input(host, this).is_none() {
                return skipped("an input could not be prepared");
            }
            let Some((texture, legal)) = crate::external::host_texture(host, this, state) else {
                return skipped("a texture has no host copy");
            };
            if legal != state {
                return skipped("a texture cannot be in the state the DLL is told");
            }
            raw.push(texture.as_raw());
            kept.push(texture);
        }
        if !work(host.list.as_raw(), &raw) {
            return false;
        }
        for &(resource, _, write) in &inputs {
            if write && resource != 0 {
                crate::external::output_written(resource as This);
            }
        }
        drop(kept);
        true
    });
    crate::list::external(list as This, external)
}

/// Each reason a PC dispatch was skipped, once.
fn skipped(why: &'static str) -> bool {
    static SEEN: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.contains(&why) {
        seen.push(why);
        tracing::warn!("LEONIDA_FSR_DLL: an upscale dispatch was skipped: {why}");
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loader_is_named_by_the_switch() {
        let folder = || PathBuf::from(r"C:\ffx");
        assert_eq!(asked_path(None, folder), None);
        assert_eq!(asked_path(Some(""), folder), None);
        assert_eq!(asked_path(Some("0"), folder), None);
        assert_eq!(asked_path(Some(" 1 "), folder), Some(PathBuf::from(r"C:\ffx").join(LOADER)));
        let file = r"C:\nowhere\amd_fidelityfx_loader_dx12.dll";
        assert_eq!(asked_path(Some(file), folder), Some(PathBuf::from(file)));
    }

    #[test]
    fn a_missing_loader_is_refused_before_anything_loads() {
        let gone = Path::new(r"C:\nowhere-leonida-test\amd_fidelityfx_loader_dx12.dll");
        let why = load(gone).err().unwrap_or_default();
        assert!(why.contains("is missing"), "{why}");
    }
}
