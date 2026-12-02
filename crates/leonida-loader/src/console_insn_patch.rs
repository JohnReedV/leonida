//! `monitorx` / `mwaitx` sites patched in place at their first exception
//! (`LEONIDA_MWAITX_PATCH=1`).
//!
//! The title waits for a fence in a loop of `monitorx`, a look at the value and `mwaitx`. On
//! an Intel processor each of the two is an exception, about a microsecond each in Windows'
//! dispatch, and the emulation does no more than skip the first and spin once on the second.
//! While the graphics side is behind, that loop runs for 150 ms at a time: 110,000 to 200,000
//! exceptions a second on average, over 400,000 at peaks (five runs on an i7-13620H).
//!
//! With the switch the three bytes of the site the exception came from are rewritten to what
//! the emulation does: `monitorx` a three-byte `nop`, `mwaitx` a `pause` and a `nop`. The loop
//! then spins with `pause` without leaving the title's code. Only a site that faulted is
//! rewritten, so no data or bytes in the middle of an instruction are taken for code.
//!
//! The three bytes change in one locked write of the aligned 8 or 16 bytes around them:
//! another thread running the site sees either the old instruction (which faults, and the
//! handler finds the new bytes: [`is_replacement`]) or the new one, never a mix. A site in the
//! last two bytes of 16 is left to the emulation.
//!
//! shortcut: on the console `mwaitx` lets the core rest until the value is written or its
//! timer runs out; here it spins, as the emulation did.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

/// `LEONIDA_MWAITX_PATCH=0`: disable patching wait hint sites (on by default).
pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LEONIDA_MWAITX_PATCH").is_none_or(|v| v != "0"))
}

/// `LEONIDA_CLZERO_PATCH=0`: disable patching 12-byte `clzero` loops (on by default).
pub(super) fn clzero_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LEONIDA_CLZERO_PATCH").is_none_or(|v| v != "0"))
}

/// What a wait hint's three bytes become.
pub(super) fn replacement(code: [u8; 3]) -> Option<[u8; 3]> {
    match code {
        [0x0f, 0x01, 0xfa] => Some([0x0f, 0x1f, 0x00]),
        [0x0f, 0x01, 0xfb] => Some([0xf3, 0x90, 0x90]),
        _ => None,
    }
}

/// Sites whose 12-byte `clzero` loop was patched to a `jmp rel32` trampoline.
static PATCHED_LOOPS: [AtomicUsize; 32] = [const { AtomicUsize::new(0) }; 32];

fn note_patched_loop(at: usize) {
    for slot in &PATCHED_LOOPS {
        let cur = slot.load(Relaxed);
        if cur == at {
            return;
        }
        if cur == 0 && slot.compare_exchange(0, at, std::sync::atomic::Ordering::Release, Relaxed).is_ok() {
            return;
        }
    }
}

fn is_patched_loop(at: usize) -> bool {
    PATCHED_LOOPS
        .iter()
        .any(|slot| slot.load(std::sync::atomic::Ordering::Acquire) == at)
}

/// Whether `code` at `at` starts with a replacement: the faulting thread fetched
/// the site before another thread patched it, and runs it again.
pub(super) fn is_replacement(at: usize, code: &[u8]) -> bool {
    (on() && code.len() >= 3 && [[0x0f, 0x1f, 0x00], [0xf3, 0x90, 0x90]].iter().any(|r| code[..3] == *r))
        || (clzero_on() && code.len() >= 5 && code[0] == 0xe9 && is_patched_loop(at))
}

/// The aligned word `n` bytes at `at` lie in (`n <= 8`): its address and size (8 or 16).
fn word_of_len(at: usize, n: usize) -> Option<(usize, usize)> {
    if n == 0 || n > 8 {
        return None;
    }
    if (at & 7) + n <= 8 {
        Some((at & !7, 8))
    } else if (at & 15) + n <= 16 {
        Some((at & !15, 16))
    } else {
        None
    }
}

/// The aligned word the three bytes at `at` lie in: its address and its size (8 or 16).
fn word_of(at: usize) -> Option<(usize, usize)> {
    word_of_len(at, 3)
}

/// `word` (little-endian) with the bytes `old` at `offset` replaced by `new`; None if they
/// are not `old`.
fn splice_bytes(word: u128, offset: usize, old: &[u8], new: &[u8]) -> Option<u128> {
    if old.len() != new.len() || offset + old.len() > 16 {
        return None;
    }
    let mut bytes = word.to_le_bytes();
    if &bytes[offset..offset + old.len()] != old {
        return None;
    }
    bytes[offset..offset + new.len()].copy_from_slice(new);
    Some(u128::from_le_bytes(bytes))
}

/// `word` (little-endian) with the bytes `old` at `offset` replaced by `new`; None if they
/// are not `old`.
#[cfg(test)]
fn splice(word: u128, offset: usize, old: [u8; 3], new: [u8; 3]) -> Option<u128> {
    splice_bytes(word, offset, &old, &new)
}

/// A locked compare-and-exchange of the 16 aligned bytes at `at`; whether `old` was there.
///
/// # Safety
/// `at` is 16-byte aligned, and its 16 bytes are readable and writable.
unsafe fn exchange16(at: *mut u128, old: u128, new: u128) -> bool {
    let ok: u8;
    // SAFETY: as the caller says; rbx is saved and restored around the instruction, which
    // needs it and which the compiler does not let us name.
    unsafe {
        std::arch::asm!(
            "xchg {low}, rbx",
            "lock cmpxchg16b [{at}]",
            "sete {ok}",
            "mov rbx, {low}",
            at = in(reg) at,
            low = inout(reg) new as u64 => _,
            ok = out(reg_byte) ok,
            in("rcx") (new >> 64) as u64,
            inout("rax") old as u64 => _,
            inout("rdx") (old >> 64) as u64 => _,
            options(nostack),
        );
    }
    ok != 0
}

/// Replaces the bytes `old` at `at` by `new` in one locked write; whether they were `old`.
///
/// # Safety
/// The aligned word around `at` ([`word_of_len`]) is readable and writable.
unsafe fn exchange_bytes(at: usize, old: &[u8], new: &[u8]) -> bool {
    if old.len() != new.len() {
        return false;
    }
    let Some((word, size)) = word_of_len(at, old.len()) else {
        return false;
    };
    let offset = at - word;
    if size == 8 {
        // SAFETY: aligned, readable and writable, as the caller says.
        let cell = unsafe { &*(word as *const AtomicU64) };
        let was = cell.load(Relaxed);
        let Some(now) = splice_bytes(u128::from(was), offset, old, new) else {
            return false;
        };
        return cell.compare_exchange(was, now as u64, Relaxed, Relaxed).is_ok();
    }
    // SAFETY: aligned, readable; a torn read only makes the exchange fail.
    let was = unsafe { (word as *const u128).read_volatile() };
    let Some(now) = splice_bytes(was, offset, old, new) else {
        return false;
    };
    // SAFETY: aligned, readable and writable, as the caller says.
    unsafe { exchange16(word as *mut u128, was, now) }
}

/// Replaces the three bytes `old` at `at` by `new` in one locked write; whether they were `old`.
///
/// # Safety
/// The aligned word around `at` ([`word_of`]) is readable and writable.
unsafe fn exchange(at: usize, old: [u8; 3], new: [u8; 3]) -> bool {
    // SAFETY: forwarded to `exchange_bytes` with the same precondition.
    unsafe { exchange_bytes(at, &old, &new) }
}

/// Length and 16-byte-aligned stride of a `clzero` 12-byte loop trampoline.
const CLZERO_TRAMP_LEN: usize = 77;
const CLZERO_TRAMP_STRIDE: usize = 80;
/// Maximum ±distance from a site for `jmp rel32` (staying safely inside ±2 GiB).
const REL32_REACH: usize = 0x7000_0000;

struct Slab {
    base: usize,
    used: usize,
}

static SLABS: Mutex<Vec<Slab>> = Mutex::new(Vec::new());
static CLZERO_PATCHED: AtomicU64 = AtomicU64::new(0);

fn in_rel32_range(from_next: usize, to: usize) -> Option<i32> {
    let delta = (to as i128).checked_sub(from_next as i128)?;
    i32::try_from(delta).ok()
}

/// Allocates a 4 KiB page within [`REL32_REACH`] of `near` for trampolines.
fn alloc_near(near: usize) -> Option<usize> {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_FREE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualQuery,
    };
    const GRAN: usize = 0x1_0000;
    let lo = near.saturating_sub(REL32_REACH).max(GRAN);
    let hi = near.saturating_add(REL32_REACH);
    let try_at = |addr: usize| -> Option<usize> {
        // SAFETY: reserves and commits a fresh 4 KiB page for our trampolines.
        let p = unsafe { VirtualAlloc(addr as *const _, 4096, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE) } as usize;
        (p != 0 && in_rel32_range(near + 5, p).is_some() && in_rel32_range(p + CLZERO_TRAMP_LEN, near + 12).is_some())
            .then_some(p)
    };
    // Probe forward from `near`, skipping occupied regions via `VirtualQuery`.
    let mut probe = (near + GRAN) & !(GRAN - 1);
    let mut steps = 0usize;
    while probe < hi && steps < 4096 {
        steps += 1;
        // SAFETY: plain out structure filled by Windows.
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: valid out pointer.
        if unsafe { VirtualQuery(probe as *const _, &mut m, size_of_val(&m)) } == 0 {
            break;
        }
        let region_end = (m.BaseAddress as usize).saturating_add(m.RegionSize);
        if m.State == MEM_FREE {
            let aligned = probe.next_multiple_of(GRAN);
            if aligned + 4096 <= region_end && let Some(p) = try_at(aligned) {
                return Some(p);
            }
        }
        let next = region_end.next_multiple_of(GRAN);
        if next <= probe {
            break;
        }
        probe = next;
    }
    // Probe backward from `near` in 64 KiB steps.
    let mut probe = (near & !(GRAN - 1)).saturating_sub(GRAN);
    let mut steps = 0usize;
    while probe >= lo && steps < 4096 {
        steps += 1;
        // SAFETY: plain out structure filled by Windows.
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: valid out pointer.
        if unsafe { VirtualQuery(probe as *const _, &mut m, size_of_val(&m)) } == 0 {
            break;
        }
        if m.State == MEM_FREE {
            let aligned = probe & !(GRAN - 1);
            if aligned >= m.BaseAddress as usize && let Some(p) = try_at(aligned) {
                return Some(p);
            }
        }
        let base = m.BaseAddress as usize;
        if base <= lo {
            break;
        }
        probe = base.saturating_sub(GRAN) & !(GRAN - 1);
    }
    None
}

/// Emits the 77-byte leaf trampoline for `clzero; add rax, 0x40; cmp rax, <end_reg>; jb -12`
/// at `at` (returning to `at + 12`). Clobbers only `rax` and `rflags` and touches no stack.
fn encode_clzero_trampoline(at: usize, tramp: usize, cmp_bytes: [u8; 3]) -> Option<[u8; CLZERO_TRAMP_LEN]> {
    let back_disp = in_rel32_range(tramp + CLZERO_TRAMP_LEN, at + 12)?;
    let mut buf = [0u8; CLZERO_TRAMP_LEN];
    // mov qword ptr [rax], 0
    buf[0..7].copy_from_slice(&[0x48, 0xc7, 0x00, 0x00, 0x00, 0x00, 0x00]);
    // mov qword ptr [rax + 8*k], 0 for k = 1..8
    for k in 1..8usize {
        let off = 7 + (k - 1) * 8;
        buf[off..off + 8].copy_from_slice(&[0x48, 0xc7, 0x40, (k * 8) as u8, 0x00, 0x00, 0x00, 0x00]);
    }
    // add rax, 0x40
    buf[63..67].copy_from_slice(&[0x48, 0x83, 0xc0, 0x40]);
    // cmp rax, <end_reg>
    buf[67..70].copy_from_slice(&cmp_bytes);
    // jb loop (72 bytes back: -72 = 0xb8)
    buf[70..72].copy_from_slice(&[0x72, (-72i8) as u8]);
    // jmp rel32 (at + 12)
    buf[72] = 0xe9;
    buf[73..77].copy_from_slice(&back_disp.to_le_bytes());
    Some(buf)
}

/// Allocates and writes a trampoline near `at`, leaving its page `PAGE_EXECUTE_READ`.
fn emit_clzero_trampoline(at: usize, cmp_bytes: [u8; 3]) -> Option<usize> {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut slabs = SLABS.lock().unwrap_or_else(|e| e.into_inner());
    let slot = slabs
        .iter_mut()
        .find(|s| {
            s.used + CLZERO_TRAMP_STRIDE <= 4096
                && in_rel32_range(at + 5, s.base + s.used).is_some()
                && in_rel32_range(s.base + s.used + CLZERO_TRAMP_LEN, at + 12).is_some()
        })
        .map(|s| {
            let p = s.base + s.used;
            (s.base, p, false)
        });
    let (slab_base, tramp, fresh) = match slot {
        Some(found) => found,
        None => {
            let base = alloc_near(at)?;
            slabs.push(Slab { base, used: 0 });
            (base, base, true)
        }
    };
    let bytes = encode_clzero_trampoline(at, tramp, cmp_bytes)?;
    let mut old = 0u32;
    // SAFETY: `slab_base` is a 4 KiB page owned by `SLABS`; we hold `SLABS` so no other writer
    // runs concurrently, and existing trampolines in `slab_base` stay executable throughout.
    unsafe {
        if !fresh && VirtualProtect(slab_base as *const _, 4096, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), tramp as *mut u8, bytes.len());
        VirtualProtect(slab_base as *const _, 4096, PAGE_EXECUTE_READ, &mut old);
        FlushInstructionCache(GetCurrentProcess(), tramp as *const _, bytes.len());
    }
    if let Some(s) = slabs.iter_mut().find(|s| s.base == slab_base) {
        s.used += CLZERO_TRAMP_STRIDE;
    }
    Some(tramp)
}

/// Patches a 12-byte `clzero; add rax, 0x40; cmp rax, <end_reg>; jb -12` loop at `at`
/// to `jmp rel32` into an executable leaf trampoline; whether it patched the site.
///
/// # Safety
/// `at` is the address of a `clzero` loop the processor just refused, in the title's code.
pub(super) unsafe fn clzero_loop(at: usize, code: &[u8]) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    if !clzero_on()
        || code.len() != 12
        || code[0..7] != [0x0f, 0x01, 0xfc, 0x48, 0x83, 0xc0, 0x40]
        || !(code[7] == 0x48 || code[7] == 0x4c)
        || code[8] != 0x39
        || code[9] >> 6 != 3
        || code[9] & 7 != 0
        || code[10..12] != [0x72, 0xf4]
        || is_patched_loop(at)
    {
        return false;
    }
    let Some((word, size)) = word_of_len(at, 5) else {
        return false;
    };
    if PATCHING.swap(true, std::sync::atomic::Ordering::Acquire) {
        return false;
    }
    let done = if is_patched_loop(at) {
        false
    } else if let Some(tramp) = emit_clzero_trampoline(at, [code[7], code[8], code[9]])
        && let Some(disp) = in_rel32_range(at + 5, tramp)
    {
        let mut jmp = [0u8; 5];
        jmp[0] = 0xe9;
        jmp[1..5].copy_from_slice(&disp.to_le_bytes());
        // Record before the atomic write so any thread racing with `0f 01 fc` sees the site.
        note_patched_loop(at);
        let mut old = 0u32;
        // SAFETY: `word..word+size` lies within the faulting instruction's page; we make it
        // writable for the single atomic CAS and immediately restore `old`.
        unsafe {
            let ok = VirtualProtect(word as *const _, size, PAGE_EXECUTE_READWRITE, &mut old) != 0
                && exchange_bytes(at, &code[..5], &jmp);
            if old != 0 {
                VirtualProtect(word as *const _, size, old, &mut old);
            }
            FlushInstructionCache(GetCurrentProcess(), word as *const _, size);
            ok
        }
    } else {
        false
    };
    PATCHING.store(false, std::sync::atomic::Ordering::Release);
    if done {
        let count = CLZERO_PATCHED.fetch_add(1, Relaxed) + 1;
        tracing::info!(at = format_args!("{at:#x}"), count, "patched 12-byte clzero loop to native trampoline (LEONIDA_CLZERO_PATCH=0 to disable)");
    }
    done
}

/// Sites patched, sites left to the emulation (no room for one write, or their page could not
/// be made writable), exceptions on sites already patched, and the wait hints emulated since
/// the last line.
static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
const PATCHED: usize = 0;
const LEFT: usize = 1;
const STALE: usize = 2;
const HINTS: usize = 3;
/// When the last line was written, in milliseconds.
static LINE_AT: AtomicU64 = AtomicU64::new(0);
/// Taken while a site is patched: two threads changing the protection of one page at once
/// would leave it read-only under the other's write. A thread that finds it taken leaves its
/// site to the emulation this time.
static PATCHING: AtomicBool = AtomicBool::new(false);

/// A wait hint emulated (counted for the line).
pub(super) fn emulated() {
    COUNTS[HINTS].fetch_add(1, Relaxed);
}

/// An exception on a site already patched.
pub(super) fn stale() {
    COUNTS[STALE].fetch_add(1, Relaxed);
}

/// Patches the wait hint at `at` whose three bytes are `code`; whether it did.
///
/// # Safety
/// `at` is the address of a wait hint the processor just refused, in the title's code.
pub(super) unsafe fn site(at: usize, code: [u8; 3]) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let (Some(new), Some((word, size))) = (replacement(code), word_of(at)) else {
        COUNTS[LEFT].fetch_add(1, Relaxed);
        return false;
    };
    if PATCHING.swap(true, Relaxed) {
        return false;
    }
    let mut old = 0u32;
    // SAFETY: the site's own page (an aligned word never crosses one), made writable for the
    // write and given back its protection; the word lies in it, so it is readable.
    let done = unsafe {
        let done = VirtualProtect(word as *const _, size, PAGE_EXECUTE_READWRITE, &mut old) != 0
            && exchange(at, code, new);
        if old != 0 {
            VirtualProtect(word as *const _, size, old, &mut old);
        }
        FlushInstructionCache(GetCurrentProcess(), word as *const _, size);
        done
    };
    PATCHING.store(false, Relaxed);
    COUNTS[if done { PATCHED } else { LEFT }].fetch_add(1, Relaxed);
    done
}

/// A line a second while the switch is on: wait hints emulated a second, and the sites. A
/// patched site runs in the title's code and is not counted.
pub(super) fn line(now_us: u64) {
    let now = now_us / 1000;
    let last = LINE_AT.load(Relaxed);
    if now < last + 1_000 || LINE_AT.compare_exchange(last, now, Relaxed, Relaxed).is_err() {
        return;
    }
    let hints = COUNTS[HINTS].swap(0, Relaxed);
    if last == 0 {
        return;
    }
    tracing::info!(
        "console wait hints (LEONIDA_MWAITX_PATCH=1): monitorx and mwaitx exceptions {:.0} a second; sites patched {} (they run in \
         the title's code since, uncounted), left to the emulation {}, exceptions on patched sites {}",
        hints as f64 * 1e3 / (now - last) as f64,
        COUNTS[PATCHED].load(Relaxed),
        COUNTS[LEFT].load(Relaxed),
        COUNTS[STALE].load(Relaxed),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_become_what_their_emulation_does() {
        assert_eq!(replacement([0x0f, 0x01, 0xfa]), Some([0x0f, 0x1f, 0x00]));
        assert_eq!(replacement([0x0f, 0x01, 0xfb]), Some([0xf3, 0x90, 0x90]));
        assert_eq!(replacement([0x0f, 0x01, 0xfc]), None, "clzero is not a hint");
        assert!(is_replacement(0, &[0xf3, 0x90, 0x90, 0xcc]));
        assert!(is_replacement(0, &[0x0f, 0x1f, 0x00]));
        assert!(!is_replacement(0, &[0x0f, 0x01, 0xfb]));
        assert!(!is_replacement(0, &[0xf3, 0x90]));
        assert!(!is_replacement(0x1234, &[0xe9, 0, 0, 0, 0]));
    }

    #[test]
    fn the_word_holds_all_three_bytes() {
        assert_eq!(word_of(0x1000), Some((0x1000, 8)));
        assert_eq!(word_of(0x1005), Some((0x1000, 8)));
        assert_eq!(word_of(0x1006), Some((0x1000, 16)));
        assert_eq!(word_of(0x1007), Some((0x1000, 16)));
        assert_eq!(word_of(0x100d), Some((0x1008, 8)));
        assert_eq!(word_of(0x100e), None);
        assert_eq!(word_of(0x100f), None);
        assert_eq!(word_of(0x1016), Some((0x1010, 16)));
    }

    #[test]
    fn only_the_three_bytes_change() {
        let word = u128::from_le_bytes(std::array::from_fn(|i| i as u8));
        let now = splice(word, 4, [4, 5, 6], [0xaa, 0xbb, 0xcc]).expect("the bytes are there");
        let mut want: [u8; 16] = std::array::from_fn(|i| i as u8);
        want[4..7].copy_from_slice(&[0xaa, 0xbb, 0xcc]);
        assert_eq!(now.to_le_bytes(), want);
        assert_eq!(splice(word, 4, [4, 5, 7], [0; 3]), None);
    }

    #[test]
    fn locked_writes_of_8_and_16_bytes() {
        #[repr(align(16))]
        struct Block([u8; 32]);
        for at in [0usize, 3, 5, 6, 9, 13, 16, 21] {
            let mut block = Block([0x90; 32]);
            block.0[at..at + 3].copy_from_slice(&[0x0f, 0x01, 0xfb]);
            let base = block.0.as_mut_ptr() as usize;
            // SAFETY: our own block, 16-byte aligned, readable and writable.
            assert!(unsafe { exchange(base + at, [0x0f, 0x01, 0xfb], [0xf3, 0x90, 0x90]) }, "at {at}");
            let mut want = [0x90u8; 32];
            want[at] = 0xf3;
            assert_eq!(block.0, want, "at {at}");
            // Bytes that are not the old ones any more: nothing is written.
            // SAFETY: as above.
            assert!(!unsafe { exchange(base + at, [0x0f, 0x01, 0xfb], [0; 3]) });
            assert_eq!(block.0, want);
        }
        let mut block = Block([0x90; 32]);
        block.0[14..17].copy_from_slice(&[0x0f, 0x01, 0xfb]);
        // SAFETY: as above.
        assert!(!unsafe { exchange(block.0.as_mut_ptr() as usize + 14, [0x0f, 0x01, 0xfb], [0; 3]) });
    }

    /// A wait loop in executable memory of our own: patched in a read-only, executable page,
    /// its protection given back, and the patched code runs on any processor.
    #[test]
    fn a_site_is_patched_in_executable_code_and_runs() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, VirtualAlloc,
            VirtualFree, VirtualProtect, VirtualQuery,
        };
        // monitorx; mwaitx; ret
        let code = [0x0f, 0x01, 0xfa, 0x0f, 0x01, 0xfb, 0xc3];
        // SAFETY: a page of our own, written while writable, then made read-only and
        // executable; the patched code is two hints and a return, called without arguments.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as usize;
            assert_ne!(page, 0);
            std::ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len());
            let mut old = 0u32;
            assert_ne!(VirtualProtect(page as *const _, 4096, PAGE_EXECUTE_READ, &mut old), 0);
            assert!(site(page, [0x0f, 0x01, 0xfa]));
            assert!(site(page + 3, [0x0f, 0x01, 0xfb]));
            let bytes = std::slice::from_raw_parts(page as *const u8, code.len());
            assert_eq!(bytes, [0x0f, 0x1f, 0x00, 0xf3, 0x90, 0x90, 0xc3]);
            let mut m: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            assert_ne!(VirtualQuery(page as *const _, &mut m, size_of_val(&m)), 0);
            assert_eq!(m.Protect, PAGE_EXECUTE_READ, "the page's protection is given back");
            let run: extern "C" fn() = std::mem::transmute(page);
            run();
            VirtualFree(page as *mut _, 0, MEM_RELEASE);
        }
    }

    /// A 12-byte `clzero` loop in read-only executable memory: patched in place to a native
    /// trampoline, its page protection restored, zeroes `[start..end)` natively, returns
    /// `rax == end`, and leaves surrounding bytes and other registers untouched.
    #[test]
    fn a_clzero_loop_is_patched_and_runs_natively() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, VirtualAlloc,
            VirtualFree, VirtualProtect, VirtualQuery,
        };
        // Win64 ABI helper: mov rax, rcx; mov r10, rdx; <12-byte clzero loop against r10>; ret
        // Placing the 12-byte loop at offset 16 keeps it 16-byte aligned.
        let mut code = [0x90u8; 32];
        // mov rax, rcx (48 89 c8); mov r10, rdx (49 89 d2)
        code[0..6].copy_from_slice(&[0x48, 0x89, 0xc8, 0x49, 0x89, 0xd2]);
        // jmp +8 to offset 16 (eb 08)
        code[6..8].copy_from_slice(&[0xeb, 0x08]);
        // At offset 16: clzero; add rax, 0x40; cmp rax, r10 (4c 39 d0); jb -12 (72 f4); ret (c3)
        let loop_bytes = [0x0f, 0x01, 0xfc, 0x48, 0x83, 0xc0, 0x40, 0x4c, 0x39, 0xd0, 0x72, 0xf4];
        code[16..28].copy_from_slice(&loop_bytes);
        code[28] = 0xc3;
        // SAFETY: allocates an executable test page, patches the clzero loop in it, restores RX,
        // and calls the Win64 stub on a local aligned buffer.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as usize;
            assert_ne!(page, 0);
            std::ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len());
            let mut old = 0u32;
            assert_ne!(VirtualProtect(page as *const _, 4096, PAGE_EXECUTE_READ, &mut old), 0);
            let loop_at = page + 16;
            assert!(clzero_loop(loop_at, &loop_bytes));
            let patched = std::slice::from_raw_parts(loop_at as *const u8, 12);
            assert_eq!(patched[0], 0xe9);
            assert!(is_replacement(loop_at, patched));
            let mut m: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            assert_ne!(VirtualQuery(page as *const _, &mut m, size_of_val(&m)), 0);
            assert_eq!(m.Protect, PAGE_EXECUTE_READ, "the page's protection is given back");

            #[repr(align(64))]
            struct Buf([u8; 4096]);
            let mut buf = Buf([0xaa; 4096]);
            let start = buf.0.as_mut_ptr().add(64) as usize;
            let end = start + 19 * 64;
            let run: extern "C" fn(usize, usize) -> usize = std::mem::transmute(page);
            let out_rax = run(start, end);
            assert_eq!(out_rax, end);
            assert!(buf.0[..64].iter().all(|&b| b == 0xaa), "leading guard untouched");
            assert!(buf.0[64..64 + 19 * 64].iter().all(|&b| b == 0), "range zeroed");
            assert!(buf.0[64 + 19 * 64..].iter().all(|&b| b == 0xaa), "trailing guard untouched");
            VirtualFree(page as *mut _, 0, MEM_RELEASE);
        }
    }
}
