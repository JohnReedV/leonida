//! GPU hashing and comparison of 64 KiB pieces of card-resident buffer copies
//! (`CARD_COMPARE` for a single contiguous run and `CARD_COMPARE_LIST` to batch
//! multiple disjoint piece runs of a shadow into one compute dispatch).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::*;
use crate::shadow::{CardSpan, Shadow};

/// The compare of a declared range of a copy in the card's memory with
/// its bytes from before, one group per 64 KiB piece (cut at multiples of
/// 64 KiB of title memory, as `Shadow::card_piece` cuts them): `differs`
/// gets a dword per piece, odd where a byte differs. The offsets are widened
/// to 16 bytes; buffers are multiples of 64 KiB, and a piece flagged for a
/// byte just outside the range costs a fetch that finds nothing.
///
/// A piece's 64 threads walk it side by side, each every 64th 16 bytes, and
/// reduce their 64 partial hashes in a 6-step parallel tree (`torn::finish`
/// uses the exact same reduction order).
pub(crate) const CARD_COMPARE: &str = r#"
#define RS "RootConstants(num32BitConstants=6, b0), SRV(t0), UAV(u0), UAV(u1)"
cbuffer Span : register(b0) {
    uint first;    // the first piece
    uint skew;     // where the copy starts in its piece 0
    uint size;     // the copy's buffer, in bytes (a multiple of 64 KiB)
    uint pieces;
    uint out_at;   // the first piece's dword in `differs`, in bytes
    uint compare;  // 0: the hashes are stored; else compared with those stored (2: and then stored)
};
ByteAddressBuffer now : register(t0);
// 16 bytes per piece of the copy: the hash of its bytes when they were
// last sent up (or hashed whole, the first time).
RWByteAddressBuffer hashes : register(u0);
RWByteAddressBuffer differs : register(u1);
groupshared uint4 parts[64];
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_GroupID, uint thread : SV_GroupIndex) {
    uint piece = first + id.x;
    uint lo = piece * 65536u;
    lo = lo > skew ? lo - skew : 0u;
    uint hi = min((piece + 1u) * 65536u - skew, size);
    lo = lo & ~15u;
    hi = (hi + 15u) & ~15u;
    uint4 h = uint4(0x9E3779B9u, 0x85EBCA6Bu, 0xC2B2AE35u, 0x27D4EB2Fu) + thread;
    uint at = lo + thread * 16u;
    // Eight loads at once: one after the other, each waits for memory.
    [loop]
    for (; at + 7168u < hi; at += 8192u) {
        uint4 v0 = now.Load4(at + 0u);
        uint4 v1 = now.Load4(at + 1024u);
        uint4 v2 = now.Load4(at + 2048u);
        uint4 v3 = now.Load4(at + 3072u);
        uint4 v4 = now.Load4(at + 4096u);
        uint4 v5 = now.Load4(at + 5120u);
        uint4 v6 = now.Load4(at + 6144u);
        uint4 v7 = now.Load4(at + 7168u);
        h = (h ^ v0) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
        h = (h ^ v1) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
        h = (h ^ v2) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
        h = (h ^ v3) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
        h = (h ^ v4) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
        h = (h ^ v5) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
        h = (h ^ v6) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
        h = (h ^ v7) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
    }
    [loop]
    for (; at < hi; at += 1024u) {
        h = (h ^ now.Load4(at)) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
    }
    parts[thread] = h;
    GroupMemoryBarrierWithGroupSync();
    [unroll]
    for (uint stride = 32u; stride > 0u; stride >>= 1u) {
        if (thread < stride) {
            uint4 cur = (parts[thread] ^ parts[thread + stride]) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
            parts[thread] = cur.yzwx ^ (cur >> 15);
        }
        GroupMemoryBarrierWithGroupSync();
    }
    if (thread != 0u) return;
    h = parts[0];
    if (compare != 0u) {
        // The flag, and above it 31 bits of the hash (`torn`).
        uint folded = h.x ^ (h.y * 3u) ^ (h.z * 5u) ^ (h.w * 7u);
        differs.Store(out_at + id.x * 4u, (folded << 1u) | (any(h != hashes.Load4(piece * 16u)) ? 1u : 0u));
        // With the copy-back on its own thread: the next compare of the
        // piece finds what is written from here on.
        if (compare == 2u) hashes.Store4(piece * 16u, h);
    } else {
        hashes.Store4(piece * 16u, h);
    }
}
"#;

/// Piece-list variant of [`CARD_COMPARE`]: hashes or compares an arbitrary list
/// of disjoint pieces of one shadow in a single dispatch. Each entry in `table`
/// is `uint2(piece, (out_dword << 2) | mode)`.
const CARD_COMPARE_LIST: &str = r#"
#define RS "RootConstants(num32BitConstants=4, b0), SRV(t0), UAV(u0), UAV(u1), SRV(t1)"
cbuffer Batch : register(b0) {
    uint skew;
    uint size;
    uint table_at;
    uint count;
};
ByteAddressBuffer now : register(t0);
RWByteAddressBuffer hashes : register(u0);
RWByteAddressBuffer differs : register(u1);
ByteAddressBuffer table : register(t1);
groupshared uint4 parts[64];
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_GroupID, uint thread : SV_GroupIndex) {
    if (id.x >= count) return;
    uint2 entry = table.Load2(table_at + id.x * 8u);
    uint piece = entry.x;
    uint mode = entry.y & 3u;
    uint out_byte = entry.y & ~3u;
    uint lo = piece * 65536u;
    lo = lo > skew ? lo - skew : 0u;
    uint hi = min((piece + 1u) * 65536u - skew, size);
    lo = lo & ~15u;
    hi = (hi + 15u) & ~15u;
    uint4 h = uint4(0x9E3779B9u, 0x85EBCA6Bu, 0xC2B2AE35u, 0x27D4EB2Fu) + thread;
    uint at = lo + thread * 16u;
    [loop]
    for (; at + 7168u < hi; at += 8192u) {
        uint4 v0 = now.Load4(at + 0u);
        uint4 v1 = now.Load4(at + 1024u);
        uint4 v2 = now.Load4(at + 2048u);
        uint4 v3 = now.Load4(at + 3072u);
        uint4 v4 = now.Load4(at + 4096u);
        uint4 v5 = now.Load4(at + 5120u);
        uint4 v6 = now.Load4(at + 6144u);
        uint4 v7 = now.Load4(at + 7168u);
        h = (h ^ v0) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
        h = (h ^ v1) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
        h = (h ^ v2) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
        h = (h ^ v3) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
        h = (h ^ v4) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
        h = (h ^ v5) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
        h = (h ^ v6) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
        h = (h ^ v7) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
    }
    [loop]
    for (; at < hi; at += 1024u) {
        h = (h ^ now.Load4(at)) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
        h = h.yzwx ^ (h >> 15);
    }
    parts[thread] = h;
    GroupMemoryBarrierWithGroupSync();
    [unroll]
    for (uint stride = 32u; stride > 0u; stride >>= 1u) {
        if (thread < stride) {
            uint4 cur = (parts[thread] ^ parts[thread + stride]) * uint4(0x01000193u, 0x9E3779B1u, 0x85EBCA77u, 0xC2B2AE3Du);
            parts[thread] = cur.yzwx ^ (cur >> 15);
        }
        GroupMemoryBarrierWithGroupSync();
    }
    if (thread != 0u) return;
    h = parts[0];
    if (mode != 0u) {
        uint folded = h.x ^ (h.y * 3u) ^ (h.z * 5u) ^ (h.w * 7u);
        differs.Store(out_byte, (folded << 1u) | (any(h != hashes.Load4(piece * 16u)) ? 1u : 0u));
        if (mode == 2u) hashes.Store4(piece * 16u, h);
    } else {
        hashes.Store4(piece * 16u, h);
    }
}
"#;

/// Whether multi-span shadows batch their piece hashes/compares through
/// [`CARD_COMPARE_LIST`] (`LEONIDA_CARD_COMPARE_BATCH=0` disables).
fn batch_on() -> bool {
    crate::toggled!("LEONIDA_CARD_COMPARE_BATCH")
}

struct ListPipe {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

// SAFETY: D3D12 root signatures and pipeline states are free-threaded.
unsafe impl Send for ListPipe {}
// SAFETY: see `Send` above.
unsafe impl Sync for ListPipe {}

fn list_pipe(host: &Host) -> Option<&'static ListPipe> {
    static PIPE: OnceLock<Option<ListPipe>> = OnceLock::new();
    PIPE.get_or_init(|| {
        let code = compile(CARD_COMPARE_LIST, windows::core::s!("main"), windows::core::s!("cs_5_1")).ok()?;
        // SAFETY: compiled bytecode lives through creation; root signature is embedded.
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
            name(&pso, || "leonida: batched card compare".into());
            Some(ListPipe { root, pso })
        }
    })
    .as_ref()
}

/// Pre-compiles the batched card-compare compute pass during loading.
pub(super) fn prewarm(host: &Host) {
    if batch_on() {
        let _ = list_pipe(host);
    }
}

/// Upload buffer holding packed `[piece, (out_dword << 2) | mode]` entries for
/// one submission's `sync` or `check` batched compares.
pub(super) struct Table {
    buffer: ID3D12Resource,
    data: usize,
    size: u64,
}

// SAFETY: D3D12 resource is free-threaded and mapping is uniquely owned while out of pool.
unsafe impl Send for Table {}

static SPARE_TABLES: Mutex<Vec<Table>> = Mutex::new(Vec::new());
const MAX_KEPT_BYTES: u64 = 16 << 20;

fn take_table(host: &Host, bytes: u64) -> Option<Table> {
    {
        let mut spare = SPARE_TABLES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = spare.iter().enumerate().filter(|(_, t)| t.size >= bytes).min_by_key(|(_, t)| t.size).map(|(i, _)| i) {
            return Some(spare.swap_remove(i));
        }
    }
    let size = bytes.max(64 << 10).next_power_of_two();
    let (buffer, data) = host.upload_buffer(size)?;
    name(&buffer, || "leonida: card compare piece list".into());
    Some(Table {
        buffer,
        data: data as usize,
        size,
    })
}

pub(super) fn give_back(tables: Vec<Table>) {
    if tables.is_empty() {
        return;
    }
    let mut spare = SPARE_TABLES.lock().unwrap_or_else(|e| e.into_inner());
    spare.extend(tables);
    spare.sort_by_key(|t| std::cmp::Reverse(t.size));
    while spare.iter().map(|t| t.size).sum::<u64>() > MAX_KEPT_BYTES {
        spare.remove(0);
    }
}

#[inline]
fn encode_entry(piece: u32, out_dword: u32, mode: u32) -> [u32; 2] {
    debug_assert!(mode <= 2);
    debug_assert!(out_dword < (1 << 30));
    [piece, (out_dword << 2) | (mode & 3)]
}

fn write_entries(table: &Table, entries: &[[u32; 2]]) {
    const BATCH: usize = 512;
    let mut stage = [[0u32; 2]; BATCH];
    let mut dst = table.data as *mut [u32; 2];
    for chunk in entries.chunks(BATCH) {
        stage[..chunk.len()].copy_from_slice(chunk);
        // SAFETY: caller sized `table` for at least `entries.len() * 8` bytes.
        unsafe {
            std::ptr::copy_nonoverlapping(stage.as_ptr(), dst, chunk.len());
            dst = dst.add(chunk.len());
        }
    }
}

/// One pass of [`CARD_COMPARE`] over a span's pieces, into `differs` from
/// dword `at` on (`mode` as the shader's `compare`): a group per piece, in
/// parts a dispatch can hold.
///
/// # Safety
/// The list is open with the compare's root signature, pipeline and buffers
/// set, and the pieces lie in the buffer.
pub(super) unsafe fn card_pass(list: &ID3D12GraphicsCommandList, span: &CardSpan, size: u32, at: u32, mode: u32) {
    const MOST: u32 = D3D12_CS_DISPATCH_MAX_THREAD_GROUPS_PER_DIMENSION;
    let mut done = 0;
    while done < span.pieces {
        let n = (span.pieces - done).min(MOST);
        let constants = [span.first + done, span.skew, size, n, (at + done) * 4, mode];
        // SAFETY: the caller's.
        unsafe {
            list.SetComputeRoot32BitConstants(0, 6, constants.as_ptr().cast(), 0);
            list.Dispatch(n, 1, 1);
        }
        done += n;
    }
}

/// One batched [`CARD_COMPARE_LIST`] dispatch over `count` entries starting at
/// `table_byte_offset` in the currently bound `t1` table.
///
/// # Safety
/// The list is open with `ListPipe` root signature, pipeline, `t0`, `u0`, `u1`,
/// and `t1` bound, and all referenced pieces lie within the buffer.
unsafe fn list_dispatch(list: &ID3D12GraphicsCommandList, skew: u32, size: u32, table_byte_offset: u32, count: u32) {
    const MOST: u32 = D3D12_CS_DISPATCH_MAX_THREAD_GROUPS_PER_DIMENSION;
    let mut done = 0u32;
    while done < count {
        let n = (count - done).min(MOST);
        let constants = [skew, size, table_byte_offset + done * 8, n];
        // SAFETY: the caller's.
        unsafe {
            list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
            list.Dispatch(n, 1, 1);
        }
        done += n;
    }
}

/// Records all post-upload rehash passes for `dirty`, collapsing multi-run
/// shadows into one [`CARD_COMPARE_LIST`] dispatch per shadow when enabled.
///
/// # Safety
/// `list` is open; `dirty` shadows and their card buffers stay alive through execution.
pub(super) unsafe fn record_rehash(
    host: &Host,
    list: &ID3D12GraphicsCommandList,
    pipe: &CardPipe,
    dirty: &[(Arc<Shadow>, Vec<(usize, usize)>)],
    whole: &[Arc<Shadow>],
    joins: bool,
) -> Option<Table> {
    struct Single<'a> {
        shadow: &'a Shadow,
        before: ID3D12Resource,
        size: u32,
        runs: Vec<CardSpan>,
    }
    struct Batched<'a> {
        shadow: &'a Shadow,
        before: ID3D12Resource,
        size: u32,
        skew: u32,
        table_byte_offset: u32,
        count: u32,
    }

    let can_batch = batch_on();
    let list_p = can_batch.then(|| list_pipe(host)).flatten();
    let mut singles: Vec<Single<'_>> = Vec::new();
    let mut batched: Vec<Batched<'_>> = Vec::new();
    let mut entries: Vec<[u32; 2]> = Vec::new();
    let mut total_pieces = 0u64;

    for (shadow, ranges) in dirty {
        let (Some((_, Some(before), _)), size) = (shadow.card_sides(), shadow.card_hash_size()) else {
            continue;
        };
        let runs: Vec<CardSpan> = if whole.iter().any(|s| Arc::ptr_eq(s, shadow)) {
            vec![shadow.card_run(0, usize::MAX)]
        } else {
            let mut runs: Vec<CardSpan> = Vec::new();
            for run in ranges.iter().map(|&(a, b)| shadow.card_run(a, b)) {
                match runs.last_mut() {
                    Some(last) if joins && (last.first, last.pieces) == (run.first, run.pieces) => {
                        last.to = last.to.max(run.to);
                    }
                    _ => runs.push(run),
                }
            }
            runs
        };
        let runs = if joins { crate::shadow::joined_piece_runs(runs) } else { runs };
        let piece_sum: u64 = runs.iter().map(|r| u64::from(r.pieces)).sum();
        if piece_sum == 0 {
            continue;
        }
        total_pieces += piece_sum;
        let offset_ok = entries
            .len()
            .checked_add(piece_sum as usize)
            .and_then(|end| end.checked_mul(8))
            .is_some_and(|bytes| bytes <= u32::MAX as usize);
        if list_p.is_some() && joins && runs.len() > 1 && offset_ok {
            let table_byte_offset = (entries.len() * 8) as u32;
            let skew = runs[0].skew;
            for run in &runs {
                for p in 0..run.pieces {
                    entries.push(encode_entry(run.first + p, 0, 0));
                }
            }
            batched.push(Batched {
                shadow,
                before,
                size: size as u32,
                skew,
                table_byte_offset,
                count: piece_sum as u32,
            });
        } else {
            singles.push(Single {
                shadow,
                before,
                size: size as u32,
                runs,
            });
        }
    }

    let table = if !entries.is_empty() {
        take_table(host, (entries.len() * 8) as u64)
    } else {
        None
    };

    // If table allocation failed, fall back to single-run CARD_COMPARE cleanly.
    if !batched.is_empty() && table.is_none() {
        // Reconstruct singles for anything we planned to batch (rare OOM path).
        for (shadow, ranges) in dirty {
            if batched.iter().all(|b| !std::ptr::eq(b.shadow, shadow.as_ref())) {
                continue;
            }
            let (Some((_, Some(before), _)), size) = (shadow.card_sides(), shadow.card_hash_size()) else {
                continue;
            };
            let mut runs: Vec<CardSpan> = Vec::new();
            for run in ranges.iter().map(|&(a, b)| shadow.card_run(a, b)) {
                match runs.last_mut() {
                    Some(last) if joins && (last.first, last.pieces) == (run.first, run.pieces) => {
                        last.to = last.to.max(run.to);
                    }
                    _ => runs.push(run),
                }
            }
            let runs = if joins { crate::shadow::joined_piece_runs(runs) } else { runs };
            singles.push(Single {
                shadow,
                before,
                size: size as u32,
                runs,
            });
        }
        batched.clear();
    }

    let mut passes = 0u64;
    // SAFETY: caller guarantees open list and live buffers.
    unsafe {
        if !singles.is_empty() {
            list.SetComputeRootSignature(&pipe.root);
            list.SetPipelineState(&pipe.pso);
            list.SetComputeRootUnorderedAccessView(3, pipe.differs.0.GetGPUVirtualAddress());
            for s in &singles {
                list.SetComputeRootShaderResourceView(1, s.shadow.buffer.GetGPUVirtualAddress());
                list.SetComputeRootUnorderedAccessView(2, s.before.GetGPUVirtualAddress());
                for run in &s.runs {
                    card_pass(list, run, s.size, 0, 0);
                    passes += 1;
                }
            }
        }
        if let (Some(lp), Some(tbl)) = (list_p, table.as_ref())
            && !batched.is_empty()
        {
            write_entries(tbl, &entries);
            list.SetComputeRootSignature(&lp.root);
            list.SetPipelineState(&lp.pso);
            list.SetComputeRootUnorderedAccessView(3, pipe.differs.0.GetGPUVirtualAddress());
            list.SetComputeRootShaderResourceView(4, tbl.buffer.GetGPUVirtualAddress());
            for b in &batched {
                list.SetComputeRootShaderResourceView(1, b.shadow.buffer.GetGPUVirtualAddress());
                list.SetComputeRootUnorderedAccessView(2, b.before.GetGPUVirtualAddress());
                list_dispatch(list, b.skew, b.size, b.table_byte_offset, b.count);
                passes += 1;
            }
        }
    }
    CARD_PASSES[0].fetch_add(passes, Ordering::Relaxed);
    CARD_PASSES[1].fetch_add(total_pieces, Ordering::Relaxed);
    table
}

/// Checks whether a list of piece spans `(first, pieces)` has strictly disjoint
/// piece indices so parallel workgroups never race on the same `hashes[piece]`.
fn disjoint_piece_spans(spans: &[(u32, u32)]) -> bool {
    if spans.len() <= 1 {
        return true;
    }
    let mut sorted: Vec<(u32, u32)> = spans.to_vec();
    sorted.sort_unstable_by_key(|&(first, _)| first);
    sorted.windows(2).all(|w| w[0].0.saturating_add(w[0].1) <= w[1].0)
}

/// Records all post-submission compare passes for `ranges`, grouping ranges by
/// shadow and collapsing multi-range shadows with disjoint piece indices into
/// one [`CARD_COMPARE_LIST`] dispatch per shadow.
///
/// # Safety
/// `list` is open; `ranges` shadows and their card buffers stay alive through execution.
pub(super) unsafe fn record_check(
    host: &Host,
    list: &ID3D12GraphicsCommandList,
    pipe: &CardPipe,
    ranges: &[CardRange],
    flown: bool,
) -> Option<Table> {
    let can_batch = batch_on();
    let list_p = can_batch.then(|| list_pipe(host)).flatten();

    // Group compared range indices by shadow pointer, preserving insertion order.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut by_shadow: HashMap<usize, usize> = HashMap::new();
    for (idx, r) in ranges.iter().enumerate() {
        if !r.compared {
            continue;
        }
        let key = Arc::as_ptr(&r.shadow) as usize;
        if let Some(&g) = by_shadow.get(&key) {
            groups[g].push(idx);
        } else {
            by_shadow.insert(key, groups.len());
            groups.push(vec![idx]);
        }
    }

    struct BatchedGroup {
        shadow_idx: usize,
        before: ID3D12Resource,
        size: u32,
        skew: u32,
        table_byte_offset: u32,
        count: u32,
    }
    let mut single_groups: Vec<Vec<usize>> = Vec::new();
    let mut batched: Vec<BatchedGroup> = Vec::new();
    let mut entries: Vec<[u32; 2]> = Vec::new();

    for group in groups {
        let first_r = &ranges[group[0]];
        let (Some((_, Some(before), _)), size) = (first_r.shadow.card_sides(), first_r.shadow.card_hash_size()) else {
            continue;
        };
        let total_pieces: u64 = group.iter().map(|&i| u64::from(ranges[i].span.pieces)).sum();
        if total_pieces == 0 {
            continue;
        }
        let spans_key: Vec<(u32, u32)> = group.iter().map(|&i| (ranges[i].span.first, ranges[i].span.pieces)).collect();
        let offset_ok = entries
            .len()
            .checked_add(total_pieces as usize)
            .and_then(|end| end.checked_mul(8))
            .is_some_and(|bytes| bytes <= u32::MAX as usize);
        if list_p.is_some() && group.len() > 1 && offset_ok && disjoint_piece_spans(&spans_key) {
            let table_byte_offset = (entries.len() * 8) as u32;
            let skew = first_r.span.skew;
            for &i in &group {
                let r = &ranges[i];
                let mode = if flown && !r.picked { 2u32 } else { 1u32 };
                for p in 0..r.span.pieces {
                    entries.push(encode_entry(r.span.first + p, r.at + p, mode));
                }
            }
            batched.push(BatchedGroup {
                shadow_idx: group[0],
                before,
                size: size as u32,
                skew,
                table_byte_offset,
                count: total_pieces as u32,
            });
        } else {
            single_groups.push(group);
        }
    }

    let table = if !entries.is_empty() {
        take_table(host, (entries.len() * 8) as u64)
    } else {
        None
    };

    if !batched.is_empty() && table.is_none() {
        // Rare OOM fallback: run every compared range sequentially.
        single_groups.clear();
        batched.clear();
        for (idx, r) in ranges.iter().enumerate() {
            if r.compared {
                single_groups.push(vec![idx]);
            }
        }
    }

    let mut passes = 0u64;
    // SAFETY: caller guarantees open list and live buffers.
    unsafe {
        if !single_groups.is_empty() {
            list.SetComputeRootSignature(&pipe.root);
            list.SetPipelineState(&pipe.pso);
            list.SetComputeRootUnorderedAccessView(3, pipe.differs.0.GetGPUVirtualAddress());
            for group in &single_groups {
                let first_r = &ranges[group[0]];
                let (Some((_, Some(before), _)), size) = (first_r.shadow.card_sides(), first_r.shadow.card_hash_size()) else {
                    continue;
                };
                list.SetComputeRootShaderResourceView(1, first_r.shadow.buffer.GetGPUVirtualAddress());
                list.SetComputeRootUnorderedAccessView(2, before.GetGPUVirtualAddress());
                for &idx in group {
                    let r = &ranges[idx];
                    card_pass(list, &r.span, size as u32, r.at, if flown && !r.picked { 2 } else { 1 });
                    passes += 1;
                }
            }
        }
        if let (Some(lp), Some(tbl)) = (list_p, table.as_ref())
            && !batched.is_empty()
        {
            write_entries(tbl, &entries);
            list.SetComputeRootSignature(&lp.root);
            list.SetPipelineState(&lp.pso);
            list.SetComputeRootUnorderedAccessView(3, pipe.differs.0.GetGPUVirtualAddress());
            list.SetComputeRootShaderResourceView(4, tbl.buffer.GetGPUVirtualAddress());
            for b in &batched {
                let r = &ranges[b.shadow_idx];
                list.SetComputeRootShaderResourceView(1, r.shadow.buffer.GetGPUVirtualAddress());
                list.SetComputeRootUnorderedAccessView(2, b.before.GetGPUVirtualAddress());
                list_dispatch(list, b.skew, b.size, b.table_byte_offset, b.count);
                passes += 1;
            }
        }
    }
    CARD_PASSES[2].fetch_add(passes, Ordering::Relaxed);
    table
}

#[cfg(test)]
mod tests {
    use super::{disjoint_piece_spans, encode_entry};

    #[test]
    fn entry_encoding_roundtrips_out_byte_and_mode() {
        for mode in 0u32..=2 {
            for out_dword in [0u32, 1, 17, 262_143] {
                let [p, packed] = encode_entry(42, out_dword, mode);
                assert_eq!(p, 42);
                assert_eq!(packed & 3, mode);
                assert_eq!(packed & !3, out_dword * 4);
            }
        }
    }

    #[test]
    fn disjoint_piece_spans_detects_shared_boundary_piece() {
        assert!(disjoint_piece_spans(&[(0, 2), (2, 3), (10, 1)]));
        assert!(disjoint_piece_spans(&[(10, 1), (0, 2)]));
        assert!(!disjoint_piece_spans(&[(0, 3), (2, 2)]));
        assert!(!disjoint_piece_spans(&[(5, 1), (5, 1)]));
    }
}
