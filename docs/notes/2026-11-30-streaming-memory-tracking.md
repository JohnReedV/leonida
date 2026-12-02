# P-4: reduce write-tracking overhead and soft-view streaming materializations

This change packages the verified CPU memory-tracking and streaming improvements
on top of `main` (`8c5d7c5`) while excluding every tested switch or change that
regressed frame rate or stability. No shader code, profile catalog entry, or
rendering policy is changed.

## What changed

1. **DirectStorage writes straight through soft views (`xmem.rs`, `dstorage.rs`)**:
   Under `LEONIDA_SOFT_VIEWS=1`, virtual-address DirectStorage requests
   (`PAGE_DESTINATION == 0`) previously called `leonida_gpu::kernel_writing`,
   which materialized host views (`MapViewOfFile3` / `UnmapViewOfFile2`) for
   over 95% of soft pool views even though the title's CPU touched only a tiny
   fraction of them. `xmem::resolve_soft` now resolves destinations wholly
   covered by soft views into coalesced `PageRuns` and routes them through
   `into_pages`, writing directly through the backing section windows and
   notifying the GPU write tracker without materializing host mappings
   (`LEONIDA_DSTORAGE_SOFT_WRITE=0` restores the old path).
2. **Enable runtime placeholder and mapped-view write-watch tracking by default
   (`watch.rs`)**:
   - `known_placeholders()` (`LEONIDA_KNOWN_PLACEHOLDERS=0` to disable) avoids
     re-querying placeholder holes on hosts where `MemoryRegionInformationEx` is
     unavailable (such as Proton 11.0), cutting Room hole queries from ~18,000+
     to 2–5 per frame and eliminating the hole-query collapse when
     `LEONIDA_SOFT_VIEWS=1` is used.
   - `mapped_watch()` (`LEONIDA_WATCH_MAPPED=0` to disable) avoids futile
     `GetWriteWatch` calls on runtime-recorded section views, cutting refused
     write-watch queries from ~230–265 to 1–2 per frame.
3. **Zero-lock fast-reject and single-pass submission write-watch (`watch.rs`,
   `host.rs`)**:
   - When `writes(..., false)` is asked for write-watched private memory only
     (such as texture refresh probes), guarded, published, or runtime-mapped
     section-view ranges now return `None` before acquiring `Asking::hold`.
   - `ask_once` and `ask_ahead` share `prepare_ask_pieces` and `ask_grouped`,
     filtering published, guarded, and mapped views *before* grouping and
     querying both grouped ranges and singletons in a single `Asking::hold_all`
     and `journal_mut` pass (eliminating the second `ask_rest` pass).
   - Deferred `Step::Texture` and `prelude_uploads` ranges are included in the
     submission's `ask_once` batch so private write-watched textures share the
     submission's single write-watch query instead of issuing per-texture kernel
     queries on worker threads.
4. **Lower guard lock and `VirtualProtect` overhead (`watch.rs`)**:
   - `guard()` retains the `GUARDS` lock when there are no unsure holes instead
     of releasing and immediately re-acquiring it, halving lock round-trips in
     the common case.
   - `protect_here` partitions soft views from real memory runs via
     `partition_soft_blocks` and steps mixed regions in `protect_real_run` using
     OS region boundaries instead of falling back to block-by-block
     `VirtualProtect`.
   - `unguard` coalesces contiguous blocks via `block_runs`, skips
     `VirtualProtect` on soft views guarded in our books, and restores real
     contiguous runs in bulk while preserving foreign protections on allocation
     boundaries.

## Hardware and test setup

- **Host**: NVIDIA RTX 5090, Intel Core i9-14900KS, 64 GB RAM, NVIDIA 580.173.02,
  Pop!_OS 22.04, Proton 11.0, PR #155 shipping native `vkd3d-proton`/`dxil-spirv`
  DLLs.
- **Target & display**: Xbox Series X mode at native 3840x2160 internal render
  resolution, running unattended inside an isolated nested Xephyr display sized
  to 320x180 (`LEONIDA_DISP_W=320 LEONIDA_DISP_H=180`) so Xephyr's software 4K
  presentation blit (~100 ms/frame) does not mask CPU/GPU frame times.
- **Methodology**: Clean copies of the same starting save and warmed shader
  caches, identical executable basename so the native shader cache matches
  identically, quiet host with no overlapping builds or tests, default `proton`
  preset (`LEONIDA_PROFILE=proton`), stopping at world frame `+1000`. FPS is
  completed frames divided by wall-clock seconds between endpoint captures.

## Paired A/B results

### Default `proton` preset (two interleaved pairs, no extra switches)

| Pair | Window | `main` (`8c5d7c5`) | Candidate | Delta |
|---|---|---:|---:|---:|
| Pair 1 | Opening (`world +2..+80`, 78 f) | 5.87 FPS (170.4 ms/f, 13.29 s) | **8.70 FPS (115.0 ms/f, 8.97 s)** | **+48.2% FPS (-32.5% ms/f)** |
| Pair 2 | Opening (`world +2..+80`, 78 f) | 6.12 FPS (163.4 ms/f, 12.75 s) | **7.01 FPS (142.6 ms/f, 11.12 s)** | **+14.5% FPS (-12.7% ms/f)** |
| Pair 1 | First room (`world +600..+1000`, 400 f) | 10.86 FPS (92.1 ms/f, 36.82 s) | **14.28 FPS (70.0 ms/f, 28.00 s)** | **+31.5% FPS (-24.0% ms/f)** |
| Pair 2 | First room (`world +600..+1000`, 400 f) | 15.11 FPS (66.2 ms/f, 26.47 s) | **17.17 FPS (58.2 ms/f, 23.29 s)** | **+13.6% FPS (-12.1% ms/f)** |
| Pair 1 / 2 | Total run wall-clock (startup to +1000) | 199 s / 199 s | **179 s / 186 s** | **-20 s / -13 s** |

Diagnostic counter medians across the two default `proton` pairs (Pair 1 / Pair 2):

| Counter (per-frame median) | `main` (`8c5d7c5`) | Candidate |
|---|---:|---:|
| Opening: hole queries | 5,349.5 / 4,855.0 | **35.0 / 61.0** |
| Opening: refused `GetWriteWatch` | 261.5 / 265.5 | **2.0 / 2.0** |
| Opening: kernel write-watch time, ms | 84.6 / 94.4 | **26.6 / 26.0** |
| Opening: copy preparation (`copies`), ms | 100.0 / 100.2 | **27.8 / 41.0** |
| Opening: submission refreshes, ms | 70.6 / 101.5 | **29.5 / 34.8** |
| Opening: `Asking::hold` (`ranges held`) | 17 / 18 | **5 / 4** |
| Opening: `GUARDS` lock acquisitions | 1,200 / 1,172 | **642 / 530** |
| Room: hole queries | 17,857.0 / 18,863.0 | **5.0 / 2.0** |
| Room: refused `GetWriteWatch` | 232.5 / 229.0 | **2.0 / 2.0** |
| Room: kernel write-watch time, ms | 8.0 / 5.8 | **3.5 / 2.4** |
| Room: copy preparation (`copies`), ms | 32.4 / 22.8 | **9.1 / 9.2** |
| Room: submission refreshes, ms | 19.4 / 16.8 | **9.4 / 7.5** |
| Room: guard wait across threads, ms | 34.9 / 23.1 | **17.6 / 11.1** |
| Room: `Asking::hold` (`ranges held`) | 22 / 23 | **2 / 1** |
| Room: `GUARDS` lock acquisitions | 1,196 / 1,122 | **495 / 364** |

### Opt-in `LEONIDA_SOFT_VIEWS=1` (one matched pair)

When a user explicitly enables `LEONIDA_SOFT_VIEWS=1` on top of `proton`, the
new DirectStorage soft-view write path (`resolve_soft`) and default placeholder
tracking remove both the forced host materializations and the Room hole-query
collapse:

| Metric | `main` + `SOFT_VIEWS=1` | Candidate + `SOFT_VIEWS=1` | Delta |
|---|---:|---:|---:|
| Opening (`world +2..+80`, 78 f) | 13.20 FPS (75.8 ms/f, 5.91 s) | **19.78 FPS (50.6 ms/f, 3.94 s)** | **+49.8% FPS (-33.2% ms/f)** |
| First room (`world +600..+1000`, 400 f) | 11.27 FPS (88.8 ms/f, 35.50 s) | **17.41 FPS (57.4 ms/f, 22.98 s)** | **+54.5% FPS (-35.4% ms/f)** |
| Total run wall-clock (startup to +1000) | 158 s | **117 s** | **-41 s** |
| GPU-side forced materializations (`Soft::Asked`) | 129,230 | **6,044** | **-95.3%** |
| Total host materializations (`Soft::Real`) | 136,183 | **63,610** | **-53.3%** |
| DirectStorage direct writes to soft views | 0 (0 MB) | **51,462 (7,103 MB)** | — |
| Views let go untouched (`Soft::Gone`) | 122,535 | **157,129** | **+28.2%** |
| Room hole queries/frame (median) | 21,940.0 | **2.0** | **-99.99%** |
| Room copy preparation (`copies`), ms (median) | 64.5 | **9.0** | **-86.0%** |

## Experiments excluded for regressions or instability

The following switches and prototypes were tested on the same harness and
excluded from this PR:

- `LEONIDA_BARRIER_TEST=both`: regressed Room FPS (12.35 FPS, higher GPU time).
- `LEONIDA_CARD_WINDOWS_MB=6144`: increased VRAM by ~4.6 GB and regressed
  Opening (4.82 FPS) with no Room gain.
- `LEONIDA_CARD_AWAKE=0`, `LEONIDA_WAIT_RESIDENT=0`,
  `LEONIDA_PLACED_ORDER=1` + `LEONIDA_PLACED_READS=1`: no improvement.
- Deferred placeholder splitting in `xmem::map_lazy`: regressed Opening
  (7.43 -> 4.96 FPS default; 20.26 -> 19.32 FPS under `SOFT_VIEWS=1`) because
  fault-time materialization had to run placeholder split/coalesce inside the
  exception path.
- `LEONIDA_GUARD_HOT=500`: eliminated transient `mprotect` spikes but tripled
  per-submission copies and refreshes, regressing Room to 12.75 FPS.
- `LEONIDA_COPY_BESIDE=1` + `LEONIDA_STORE_BESIDE=1`: triggered a host GPU
  device removal (`0x887A0005`).
- `LEONIDA_FAULT_UNLOCKED=1`: regressed Room on default `proton` to 12.74 FPS
  with severe multi-thread `VirtualProtect` contention spikes.
- Making `LEONIDA_SOFT_VIEWS=1` default or shipping it in `gpu-profiles.json`:
  while it accelerates Opening to ~20 FPS and the matched pair above reached
  17.41 FPS in Room, earlier diagnostic probes under `LEONIDA_SOFT_VIEWS=1`
  showed higher variance in Room (10.34–14.90 FPS on runs where transient
  `VirtualProtect` spikes landed in the Room window). Keeping `resolve_soft`
  enabled in code lets users opting into `LEONIDA_SOFT_VIEWS=1` get the full
  benefit without risking regressions for default profiles or unmeasured cards.

## Scope, stability, and validation

- All 6 paired A/B runs exited with status `0`, zero crash reports, and zero
  device losses. Private captures from Opening and First Room matched baseline
  lighting, textures, and UI with no observed visual regressions.
- Only this RTX 5090 + Proton 11.0 configuration and the opening / first room
  scenes were measured; native Windows, AMD/Intel GPUs, other NVIDIA cards, and
  later scenes are unmeasured.
- Authored unit and integration tests pass under Proton 11.0:
  - `leonida-hle` (`xmem` and `dstorage` suites): 55/55 passed (including direct
    soft-view `PageRuns` coalescing, zero-materialization soft-view writes, and
    end-to-end uncompressed + ZLIB DirectStorage VA writes into soft views).
  - `leonida-gpu` (`watch::` suite): 55/59 passed, failing only the 4
    pre-existing tests that query Windows `MemoryRegionInformationEx` directly
    (unimplemented in Proton 11.0); all 4 new regression tests pass.
- Strict Windows-target workspace Clippy (`-D warnings`) passes with both
  default features and `--all-features`.
- `cargo xtask policy` and `git diff --check` pass.

Investigation, implementation, and validation were AI-assisted. Only aggregate
figures and authored prose are published; all game data, logs, and captures
remain private outside the repository.
