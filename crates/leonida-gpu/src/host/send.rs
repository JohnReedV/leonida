//! What goes up to copies in the card's memory goes up as it was when its
//! submission was prepared (`LEONIDA_SEND_OWN`, on by default; `0`: as
//! before).
//!
//! The sends were copies out of the copies' CPU sides, which the card makes
//! when it comes to the submission. By then later submissions are prepared
//! (two frames of them with `LEONIDA_RELAY`), and their refreshes have
//! written the same CPU sides: the earlier submission's shaders then read a
//! later one's bytes. For what the title's CPU writes that is as on the
//! console (it does not write what the card still reads). But the title's
//! own buffer copies are commands in its lists, and those are done by us
//! when a submission is prepared: "a value to a buffer, a draw that reads
//! it" in one submission and the same with another value in the next is
//! ordinary, and both draws read the second value.
//!
//! So each submission's bytes are taken out of the CPU sides into memory of
//! the submission's own when they are taken from the dirty lists, and the
//! card copies them from there. Runs of a few words, which a refresh that
//! sends only what changed makes many of, go as pairs of offset and value,
//! stored by one dispatch per copy; the others as a copy each.

use super::*;
use crate::shadow::Shadow;

pub(super) fn own() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LEONIDA_SEND_OWN").is_none_or(|v| v != "0"))
}

/// Runs up to this many bytes go as pairs.
const SHORT: usize = 256;

/// Whether a run of `len` bytes at offset `at` of a copy goes as pairs.
fn short(at: usize, len: usize) -> bool {
    len <= SHORT && at.is_multiple_of(4) && len.is_multiple_of(4)
}

/// Whether a run of `len` bytes at offset `at` of a copy in the card's memory
/// is no copy command of its own, but pairs of one dispatch.
pub(crate) fn goes_as_words(at: usize, len: usize) -> bool {
    own() && short(at, len)
}

/// Whether the title's bytes that go in under flights' writes
/// (`Shadow::merge_under_writes`) go in by whole words
/// (`LEONIDA_UNDER_WORDS=0`: by the bytes that changed, as before).
///
/// By bytes nearly every run (a float's three low bytes) was a copy command
/// of its own, and a submission with more than 4,096 of them stood until the
/// flights had landed: 4 to 14 ms of a steady frame (session play-1125-0203:
/// "more changed runs than a submission sends up"), for some 20 KB. Whole
/// words are pairs of one dispatch, and are not counted.
///
/// A word is taken to be the title's or the shaders', not shared: where the
/// title changed a byte of a word of which a flight's shader writes another
/// byte, that byte is as it was before the flight. The landing rests on the
/// same ([`crate::shadow::exact_back`]).
pub(crate) fn words_under() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| own() && std::env::var_os("LEONIDA_UNDER_WORDS").is_none_or(|v| v != "0"))
}

const SCATTER: &str = r#"
#define RS "RootConstants(num32BitConstants=2, b0), SRV(t0), UAV(u0)"
cbuffer Part : register(b0) { uint at; uint count; };
ByteAddressBuffer pairs : register(t0);
RWByteAddressBuffer card : register(u0);
[RootSignature(RS)]
[numthreads(256, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= count) return;
    uint2 p = pairs.Load2(at + id.x * 8u);
    card.Store(p.x, p.y);
}
"#;

/// Batched compute copy for aligned runs (`> SHORT` bytes), splitting large
/// runs into 16 KiB chunks so one dispatch per shadow replaces hundreds of
/// `CopyBufferRegion` calls and avoids `COPY_DEST -> UAV` barriers.
const COPY_RUNS: &str = r#"
#define RS "RootConstants(num32BitConstants=2, b0), SRV(t0), UAV(u0)"
cbuffer Part : register(b0) { uint ops_at; uint count; };
ByteAddressBuffer stage : register(t0);
RWByteAddressBuffer card : register(u0);
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 gid : SV_GroupID, uint tid : SV_GroupIndex) {
    if (gid.x >= count) return;
    uint4 op = stage.Load4(ops_at + gid.x * 16u);
    uint src_off = op.x;
    uint dst_off = op.y;
    uint dwords = op.z;
    if (((src_off | dst_off) & 15u) == 0u) {
        uint quads = dwords >> 2;
        uint q = tid;
        [loop]
        for (; q + 192u < quads; q += 256u) {
            uint off = q << 4;
            uint4 v0 = stage.Load4(src_off + off);
            uint4 v1 = stage.Load4(src_off + off + 1024u);
            uint4 v2 = stage.Load4(src_off + off + 2048u);
            uint4 v3 = stage.Load4(src_off + off + 3072u);
            card.Store4(dst_off + off, v0);
            card.Store4(dst_off + off + 1024u, v1);
            card.Store4(dst_off + off + 2048u, v2);
            card.Store4(dst_off + off + 3072u, v3);
        }
        [loop]
        for (; q < quads; q += 64u) {
            uint off = q << 4;
            card.Store4(dst_off + off, stage.Load4(src_off + off));
        }
        uint tail_base = quads << 2;
        uint tail = dwords - tail_base;
        if (tid < tail) {
            uint off = (tail_base + tid) << 2;
            card.Store(dst_off + off, stage.Load(src_off + off));
        }
    } else {
        for (uint i = tid; i < dwords; i += 64u) {
            uint off = i << 2;
            card.Store(dst_off + off, stage.Load(src_off + off));
        }
    }
}
"#;

/// Whether aligned `> SHORT` runs in `send::Own::record` are dispatched through
/// [`COPY_RUNS`] instead of individual `CopyBufferRegion` calls
/// (`LEONIDA_SEND_BATCH=0` falls back to `CopyBufferRegion`).
fn batch_runs_on() -> bool {
    crate::toggled!("LEONIDA_SEND_BATCH")
}

/// Chunk size (in bytes) per [`COPY_RUNS`] workgroup so large uploads fan out
/// across SMs while small runs each take one 64-thread workgroup.
const COPY_RUN_CHUNK: usize = 16384;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RunOp {
    src_off: u32,
    dst_off: u32,
    dwords: u32,
    _pad: u32,
}

struct Pass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
    copy_root: ID3D12RootSignature,
    copy_pso: ID3D12PipelineState,
}

fn pass(host: &Host) -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| {
        let code = compile(SCATTER, windows::core::s!("main"), windows::core::s!("cs_5_1")).ok()?;
        let copy_code = compile(COPY_RUNS, windows::core::s!("main"), windows::core::s!("cs_5_1")).ok()?;
        // SAFETY: the code lives through the calls; the root signature is
        // inside it.
        unsafe {
            let root: ID3D12RootSignature = host.device.CreateRootSignature(0, &code).ok()?;
            let pso: ID3D12PipelineState = host
                .device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: code.as_ptr().cast(),
                        BytecodeLength: code.len(),
                    },
                    ..Default::default()
                })
                .ok()?;
            name(&pso, || "leonida: changed words sent to the card".into());
            let copy_root: ID3D12RootSignature = host.device.CreateRootSignature(0, &copy_code).ok()?;
            let copy_pso: ID3D12PipelineState = host
                .device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&copy_root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: copy_code.as_ptr().cast(),
                        BytecodeLength: copy_code.len(),
                    },
                    ..Default::default()
                })
                .ok()?;
            name(&copy_pso, || "leonida: batched runs sent to the card".into());
            Some(Pass {
                root,
                pso,
                copy_root,
                copy_pso,
            })
        }
    })
    .as_ref()
}

/// Pre-compiles the internal scatter and batched-run compute passes on a
/// background thread so the first world submissions do not stall in `D3DCompile`.
pub(super) fn prewarm(host: &Host) {
    if own() {
        let _ = pass(host);
    }
}

/// Memory a submission's sends come from, mapped.
pub(super) struct Memory {
    buffer: ID3D12Resource,
    data: usize,
    size: u64,
    bar: bool,
}

// SAFETY: a D3D12 object (free-threaded) and its mapping, with one owner.
unsafe impl Send for Memory {}

/// What submissions that have run gave back: host-RAM (L0) / card buffers,
/// and small BAR1 upload buffers kept in their own pool.
static SPARE: Mutex<Vec<Memory>> = Mutex::new(Vec::new());
static SPARE_BAR: Mutex<Vec<Memory>> = Mutex::new(Vec::new());

/// Up to this many bytes, hybrid mode uses BAR1 upload memory so small
/// steady-state uploads copy locally inside VRAM without a PCIe read stall;
/// larger bursts use cached host RAM (`host_ram_buffer`) to avoid slow CPU
/// BAR1 writes.
const BAR_MOST: u64 = 4 << 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Always use BAR1 upload memory (`LEONIDA_SEND_HOST_RAM=0`).
    Bar,
    /// Always use cached L0 host RAM (`LEONIDA_SEND_HOST_RAM=1`).
    HostRam,
    /// Small sends (`<= BAR_MOST`) in BAR1 upload memory, large bursts in L0
    /// host RAM (default).
    Hybrid,
}

/// At most this much is kept in `SPARE` (of the card's memory, with [`on_card`]).
fn kept() -> u64 {
    if on_card() { 256 << 20 } else { 768 << 20 }
}

/// At most this much is kept in `SPARE_BAR`.
fn kept_bar() -> u64 {
    if mode() == Mode::Bar { 256 << 20 } else { 128 << 20 }
}

/// Whether the memory lies in the card's memory, written by the CPU through
/// the bus (`LEONIDA_SEND_BAR=1`): the copies on the card's drawing queue, which
/// nothing overlaps, then cross no bus. In a captured frame they took 5.4 ms of
/// the card's 30 (342 copies), and take 0.4 this way; but filling it takes the
/// submitting thread 8-9 ms a frame instead of 3 (73-93 MB, run card-3 against
/// card-1), so it is a loss while the card waits for that thread: off by
/// default.
fn on_card() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LEONIDA_SEND_BAR").is_some_and(|v| v == "1"))
}

/// How staging memory for `send::Memory` is placed (`LEONIDA_SEND_HOST_RAM`):
/// unset / `hybrid` uses BAR1 `upload_buffer` for small sends (`<= 4 MiB`) and
/// cached L0 `host_ram_buffer` for large bursts; `0` forces BAR1 always; `1`
/// forces L0 host RAM always.
fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| match std::env::var_os("LEONIDA_SEND_HOST_RAM").as_deref() {
        Some(v) if v == "0" => Mode::Bar,
        Some(v) if v == "1" => Mode::HostRam,
        _ => Mode::Hybrid,
    })
}

fn host_ram_buffer(host: &Host, size: u64) -> Option<(ID3D12Resource, *mut u8)> {
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_CUSTOM,
        CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
        MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
        ..Default::default()
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut buffer: Option<ID3D12Resource> = None;
    let mut data = std::ptr::null_mut();
    // SAFETY: plain creation and persistent CPU mapping of a read-only L0 buffer.
    let made = unsafe {
        host.device
            .CreateCommittedResource(
                &heap,
                not_resident(),
                &desc,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut buffer,
            )
            .and_then(|()| {
                let b = buffer.as_ref().ok_or_else(windows::core::Error::empty)?;
                resident(&host.device, b)?;
                b.Map(0, None, Some(&mut data))
            })
    };
    match made {
        Ok(()) => {
            MADE[0].fetch_add(1, Ordering::Relaxed);
            MADE[1].fetch_add(size, Ordering::Relaxed);
            #[cfg(feature = "diagnostics")]
            if let Some(b) = &buffer {
                crate::book::made(b, || "a host-RAM send buffer".into());
            }
            Some((buffer?, data.cast()))
        }
        Err(_) => None,
    }
}

fn memory(host: &Host, size: u64) -> Option<Memory> {
    let want_bar = !on_card()
        && match mode() {
            Mode::Bar => true,
            Mode::HostRam => false,
            Mode::Hybrid => size <= BAR_MOST,
        };
    let pool = if want_bar { &SPARE_BAR } else { &SPARE };
    {
        let mut spare = pool.lock().unwrap_or_else(|e| e.into_inner());
        let fit = spare.iter().enumerate().filter(|(_, m)| m.size >= size).min_by_key(|(_, m)| m.size).map(|(i, _)| i);
        if let Some(i) = fit {
            return Some(spare.swap_remove(i));
        }
    }
    // By doubles, so that the next of about this size finds it: what
    // submissions send differs from frame to frame.
    let min_size = if want_bar { 512 << 10 } else { 8 << 20 };
    let size = size.max(min_size).next_power_of_two();
    let (buffer, data, bar) = if on_card() {
        let (b, d) = host.mapped_card_buffer(size, false).or_else(|| host.upload_buffer(size))?;
        (b, d, false)
    } else if want_bar {
        if let Some((b, d)) = host.upload_buffer(size) {
            (b, d, true)
        } else {
            let (b, d) = host_ram_buffer(host, size)?;
            (b, d, false)
        }
    } else if let Some((b, d)) = host_ram_buffer(host, size) {
        (b, d, false)
    } else {
        let (b, d) = host.upload_buffer(size)?;
        (b, d, true)
    };
    name(&buffer, || "bytes a submission sends up".into());
    Some(Memory {
        buffer,
        data: data as usize,
        size,
        bar,
    })
}

/// The submission has run.
pub(super) fn give_back(memory: Memory) {
    let (pool, cap) = if memory.bar {
        (&SPARE_BAR, kept_bar())
    } else {
        (&SPARE, kept())
    };
    let mut spare = pool.lock().unwrap_or_else(|e| e.into_inner());
    spare.push(memory);
    spare.sort_by_key(|m| std::cmp::Reverse(m.size));
    while spare.iter().map(|m| m.size).sum::<u64>() > cap {
        spare.remove(0);
    }
}

/// Since the last frame-rate line: bytes copied, runs copied, words stored,
/// microseconds of taking them out of the CPU sides.
pub(super) static STATS: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

/// One copy's sends: fallback `CopyBufferRegion` ranges (offset in the copy,
/// in the memory, bytes), compute-batched `RunOp`s (byte offset of ops table in
/// `memory`, op count), and its scatter pairs (where in the memory, word count).
struct Copy {
    runs: Vec<(usize, u64, usize)>,
    run_ops: (u64, u32),
    pairs: (u64, u32),
}

/// Where a submission's bytes are taken to.
pub(super) struct Own {
    memory: Memory,
    copies: Vec<Copy>,
}

/// Runs whose pairs are one piece of work.
const RUNS_AT_A_TIME: usize = 1024;

/// Takes what `dirty` sends up out of the CPU sides.
pub(super) fn take(host: &Host, dirty: &[(std::sync::Arc<Shadow>, Vec<(usize, usize)>)]) -> Option<Own> {
    let began = std::time::Instant::now();
    pass(host)?;
    // Runs of whole words of the copy: only those are pairs. (A byte beside
    // them in a word may be the card's.)
    let short = |&(a, b): &(usize, usize)| short(a, b - a);
    let batch_runs = batch_runs_on();
    let mut at = 0u64;
    let mut copies = Vec::with_capacity(dirty.len());
    let mut all_run_ops: Vec<RunOp> = Vec::new();
    let mut copy_op_ranges: Vec<(usize, usize)> = Vec::with_capacity(dirty.len());
    let mut run_payloads: Vec<Vec<(usize, u64, usize)>> = Vec::with_capacity(dirty.len());
    for (_, ranges) in dirty {
        let mut fallback_runs = Vec::new();
        let mut payloads = Vec::new();
        let ops_start = all_run_ops.len();
        let mut words = 0usize;
        for &(a, b) in ranges {
            let n = b - a;
            if short(&(a, b)) {
                words += n / 4;
            } else {
                let src_at = at;
                at += (n as u64).next_multiple_of(16);
                payloads.push((a, src_at, n));
                let can_batch = batch_runs
                    && (a & 3) == 0
                    && (n & 3) == 0
                    && a.checked_add(n).is_some_and(|e| e <= u32::MAX as usize)
                    && src_at.checked_add(n as u64).is_some_and(|e| e <= u64::from(u32::MAX));
                if can_batch {
                    let mut done = 0usize;
                    while done < n {
                        let chunk = (n - done).min(COPY_RUN_CHUNK);
                        all_run_ops.push(RunOp {
                            src_off: (src_at as usize + done) as u32,
                            dst_off: (a + done) as u32,
                            dwords: (chunk / 4) as u32,
                            _pad: 0,
                        });
                        done += chunk;
                    }
                } else {
                    fallback_runs.push((a, src_at, n));
                }
            }
        }
        copy_op_ranges.push((ops_start, all_run_ops.len() - ops_start));
        run_payloads.push(payloads);
        copies.push(Copy {
            runs: fallback_runs,
            run_ops: (0, 0),
            pairs: (at, words as u32),
        });
        at += (words as u64 * 8).next_multiple_of(16);
    }
    if at == 0 {
        return None;
    }
    let ops_bytes = (all_run_ops.len() as u64) * (size_of::<RunOp>() as u64);
    let ops_base = at;
    let use_run_ops = !all_run_ops.is_empty() && ops_base.checked_add(ops_bytes).is_some_and(|e| e <= u64::from(u32::MAX));
    if use_run_ops {
        at += ops_bytes.next_multiple_of(16);
        for (copy, &(start_idx, count)) in copies.iter_mut().zip(&copy_op_ranges) {
            if count > 0 {
                copy.run_ops = (ops_base + (start_idx as u64) * 16, count as u32);
            }
        }
    } else if !all_run_ops.is_empty() {
        // Staging exceeded 4 GiB: fall back to CopyBufferRegion for every run.
        for (copy, payloads) in copies.iter_mut().zip(&run_payloads) {
            copy.runs = payloads.clone();
            copy.run_ops = (0, 0);
        }
    }
    let memory = memory(host, at)?;
    if use_run_ops {
        // Flush RunOps in 4 KiB cacheable stack chunks for full WC bursts.
        const BATCH: usize = 256;
        let mut stage = [RunOp { src_off: 0, dst_off: 0, dwords: 0, _pad: 0 }; BATCH];
        let mut dst = (memory.data + ops_base as usize) as *mut RunOp;
        for chunk in all_run_ops.chunks(BATCH) {
            stage[..chunk.len()].copy_from_slice(chunk);
            // SAFETY: inside `memory`, reserved at `ops_base..ops_base + ops_bytes`.
            unsafe {
                std::ptr::copy_nonoverlapping(stage.as_ptr(), dst, chunk.len());
                dst = dst.add(chunk.len());
            }
        }
    }
    let mut moves: Vec<(usize, usize, usize)> = Vec::new();
    let mut work: Vec<(usize, &[(usize, usize)], usize)> = Vec::new();
    for (((shadow, ranges), copy), payloads) in dirty.iter().zip(&copies).zip(&run_payloads) {
        let from = shadow.card_data() as usize;
        moves.extend(payloads.iter().map(|&(a, to, n)| (from + a, memory.data + to as usize, n)));
        if copy.pairs.1 == 0 {
            continue;
        }
        // (80,000 runs of some words a frame: in pieces of work.)
        let mut to = memory.data + copy.pairs.0 as usize;
        for ranges in ranges.chunks(RUNS_AT_A_TIME) {
            let words: usize = ranges.iter().filter(|r| short(r)).map(|r| (r.1 - r.0) / 4).sum();
            if words > 0 {
                work.push((from, ranges, to));
                to += words * 8;
            }
        }
    }
    let one = |i: usize| {
        let (from, ranges, to) = work[i];
        // Batch pairs in a 4 KiB cacheable stack buffer and flush sequentially
        // so write-combined upload memory receives full 64-byte bursts.
        const BATCH: usize = 512;
        let mut stage = [[0u32; 2]; BATCH];
        let mut n = 0usize;
        let mut to = to as *mut [u32; 2];
        for &(a, b) in ranges.iter().filter(|r| short(r)) {
            for offset in (a..b).step_by(4) {
                // SAFETY: inside the copy's mapping (its CPU side, which
                // the thread that asked, and waits, alone writes in these
                // ranges).
                let word = unsafe { ((from + offset) as *const u32).read_unaligned() };
                stage[n] = [offset as u32, word];
                n += 1;
                if n == BATCH {
                    // SAFETY: inside `memory`, which has room for every pair,
                    // disjoint per work item.
                    unsafe {
                        std::ptr::copy_nonoverlapping(stage.as_ptr(), to, n);
                        to = to.add(n);
                    }
                    n = 0;
                }
            }
        }
        if n > 0 {
            // SAFETY: inside `memory`, remaining pairs for this work item.
            unsafe { std::ptr::copy_nonoverlapping(stage.as_ptr(), to, n) };
        }
    };
    if work.len() == 1 {
        one(0);
    } else if !work.is_empty() {
        crate::land::each_under(work.len(), &one);
    }
    STATS[0].fetch_add(moves.iter().map(|m| m.2 as u64).sum(), Ordering::Relaxed);
    STATS[1].fetch_add(moves.len() as u64, Ordering::Relaxed);
    STATS[2].fetch_add(copies.iter().map(|c| u64::from(c.pairs.1)).sum(), Ordering::Relaxed);
    crate::shadow::copy_all(moves);
    STATS[3].fetch_add(began.elapsed().as_micros() as u64, Ordering::Relaxed);
    Some(Own { memory, copies })
}

impl Own {
    /// Records the sends into `list`; the copies that `looked` says are in
    /// `COPY_DEST`, the others in the common state. Those with a "before" are
    /// left readable by compute shaders.
    ///
    /// # Safety
    /// An open list of ours, whose compute state is set anew behind this.
    pub(super) unsafe fn record(
        &self,
        host: &Host,
        list: &ID3D12GraphicsCommandList,
        dirty: &[(std::sync::Arc<Shadow>, Vec<(usize, usize)>)],
        looked: impl Fn(&Shadow) -> bool,
    ) {
        let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
        let dest = D3D12_RESOURCE_STATE_COPY_DEST;
        let (mut first, mut last) = (Vec::new(), Vec::new());
        for ((shadow, _), copy) in dirty.iter().zip(&self.copies) {
            for &(a, from, n) in &copy.runs {
                // SAFETY: the caller's; live buffers, ranges inside them.
                unsafe { list.CopyBufferRegion(&shadow.buffer, a as u64, &self.memory.buffer, from, n as u64) };
            }
            let has_compute = copy.run_ops.1 > 0 || copy.pairs.1 > 0;
            let mut state = (looked(shadow) || !copy.runs.is_empty()).then_some(dest);
            if has_compute {
                if let Some(was) = state {
                    first.push(transition(&shadow.buffer, was, write));
                }
                state = Some(write);
            }
            let hashed = shadow.card_sides().is_some_and(|(_, before, _)| before.is_some());
            if let Some(was) = state
                && hashed
                && (!copy.runs.is_empty() || has_compute)
            {
                last.push(transition(&shadow.buffer, was, read));
            }
        }
        // SAFETY: the caller's; live objects.
        unsafe {
            if !first.is_empty() {
                list.ResourceBarrier(&first);
            }
            if let Some(pass) = pass(host) {
                let stage_gpu = self.memory.buffer.GetGPUVirtualAddress();
                if self.copies.iter().any(|c| c.run_ops.1 > 0) {
                    list.SetComputeRootSignature(&pass.copy_root);
                    list.SetPipelineState(&pass.copy_pso);
                    list.SetComputeRootShaderResourceView(1, stage_gpu);
                    for ((shadow, _), copy) in dirty.iter().zip(&self.copies).filter(|(_, c)| c.run_ops.1 > 0) {
                        list.SetComputeRootUnorderedAccessView(2, shadow.buffer.GetGPUVirtualAddress());
                        const MOST: u32 = D3D12_CS_DISPATCH_MAX_THREAD_GROUPS_PER_DIMENSION;
                        let (ops_at, total) = copy.run_ops;
                        let mut done = 0u32;
                        while done < total {
                            let n = (total - done).min(MOST);
                            let constants = [ops_at as u32 + done * 16, n];
                            list.SetComputeRoot32BitConstants(0, 2, constants.as_ptr().cast(), 0);
                            list.Dispatch(n, 1, 1);
                            done += n;
                        }
                    }
                }
                if self.copies.iter().any(|c| c.pairs.1 > 0) {
                    list.SetComputeRootSignature(&pass.root);
                    list.SetPipelineState(&pass.pso);
                    list.SetComputeRootShaderResourceView(1, stage_gpu);
                    for ((shadow, _), copy) in dirty.iter().zip(&self.copies).filter(|(_, c)| c.pairs.1 > 0) {
                        list.SetComputeRootUnorderedAccessView(2, shadow.buffer.GetGPUVirtualAddress());
                        const MOST: u32 = 256 * D3D12_CS_DISPATCH_MAX_THREAD_GROUPS_PER_DIMENSION;
                        let (at, words) = copy.pairs;
                        let mut done = 0;
                        while done < words {
                            let n = (words - done).min(MOST);
                            let constants = [at as u32 + done * 8, n];
                            list.SetComputeRoot32BitConstants(0, 2, constants.as_ptr().cast(), 0);
                            list.Dispatch(n.div_ceil(256), 1, 1);
                            done += n;
                        }
                    }
                }
            }
            if !last.is_empty() {
                list.ResourceBarrier(&last);
            }
        }
    }

    /// The memory, to be kept until the submission has run.
    pub(super) fn memory(self) -> Memory {
        self.memory
    }
}
