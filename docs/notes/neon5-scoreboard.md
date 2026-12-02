# Neon5 Performance Scoreboard

**Current best (`n5-` official runs on NVIDIA open driver `580.178.04`)**:
- Post-merge `cc76492` on driver `580.178.04` (`n5-580-main-check`, cold warm-up): **Opening 1.98 FPS** / **Room 5.99 FPS**
- `6dc5838` (`c2`, warm 580 cache, `n5-580-c2-check`): **Opening 21.32 FPS** / **Room 16.34 FPS** (steady segments `21.5–22.75 FPS`)
- Current `c8c` (`6dc5838` + batched `GATHER_COPY` + indexed `CARDED` / batched `probe_skip` + `COPY_RUNS` / parallel-reduced `CARD_COMPARE_LIST` + dual-lane `wave64` compute lowering; `5422a0e` reverted after driver-580 `Xid 109` bisection):
  - `n5-580-c8c-dual-1` (cold shader cache after `KEYED` addition): **Opening 11.52 FPS** / **Room 20.20 FPS** (steady segments `28.59–30.06 FPS`)
  - **`n5-580-c8c-dual-2` (warm 580 cache)**: **Opening 21.73 FPS** / **Room 29.50 FPS** (33.9 ms/frame; steady segments `28.92–30.15 FPS`, 0 frames > 100 ms in Room!)

**Goal**: Smooth, consistent >= 25.0 FPS in both Opening (`world +2..+80`, 78 frames) and First Room (`world +600..+1000`, 400 frames) at native 3840x2160 internal render on the 320x180 nested display harness (`LEONIDA_PROFILE=proton`, `WINEFSYNC=1`, fresh state dir per run), proved with >= 3 consecutive runs and verified visual correctness (`exit=0`, clean captured frames).

## Carried-Forward Official Reference (`n4-`, same boot, pre-`origin/main` merge)

| Time (PT) | Run | Commit | Base | Env / Flags | Opening FPS | Room FPS | Status | Notes |
|---|---|---|---|---|---:|---:|---|---|
| 20:07–20:14 | `n4-main-1/2` | `8c5d7c5` | `origin/main` | `proton`, `WINEFSYNC=1` | 1.10 (1.10–1.75) | 4.03 (4.03–4.05) | baseline | Worse-of-2 |
| 20:22–20:27 | `n4-tip-1/2` | `6d47517` | `perf/25fps` | `proton`, `WINEFSYNC=1` | 3.77 (3.77–3.88) | 5.06 (5.06–6.67) | baseline | Worse-of-2 |
| 20:57–21:01 | `n4-c1-1/2` | `d181aa0` | `6d47517` | `proton`, `WINEFSYNC=1` | 8.14 (8.14–8.36) | 6.46 (6.46–7.20) | kept | L0 cached host-RAM `send::Memory` (`send::take` 12.5–43.7 -> 1.65–2.11 ms) |
| 21:19–21:23 | `n4-c2-1/2` | `85a263e` | `d181aa0` | `proton`, `WINEFSYNC=1` | 3.99 (3.99–8.65) | 8.17 (8.17–8.38) | kept | Merged `card_before` sync list + barrier filter + drop post-clamp UAV; Opening regressed due to cold vkd3d disk cache (`vkd3d-proton.<exe>.cache` missed on unique exe names) |

## Runs (`n5-`, post-`origin/main` merge `cc76492`)

| Time (PT) | Run | Commit | Base | Env / Flags | Opening FPS | Room FPS | Status | Notes |
|---|---|---|---|---|---:|---:|---|---|
| 07:38 | `n5-warm-cc76492` | `cc76492` | `cc76492` | `proton`, `WINEFSYNC=1` | 3.52 | 6.66 | warm-up | Cold post-merge shader translation (2,727 shaders); populated warm cache + vkd3d cache; visual frame verified |
| 07:42–07:52 | `n5-base-1/2` | `cc76492` | `cc76492` | `proton`, `WINEFSYNC=1` | 3.77 (3.77–3.79) | 5.78 (5.78–6.33) | baseline | Worse-of-2; Opening stalled 440–500 ms/f waiting for static-sampler pipelines (74–149s total, +69..150 MB GLCache growth); Room hit 38–63 ms/f GPU drains (`sweep` + `256 lists in air`) and 162–184 ms/f submit |
| 08:11–08:19 | `n5-c1-warm` / `n5-c1-1` | wip | `cc76492` | `proton`, `WINEFSYNC=1` | 10.98 / 5.61 | 6.71 / 6.93 | refined | Root-sig dedup + static-sampler `ID3D12PipelineLibrary` + slow decay: putting static-sampler PSOs in vkd3d's `ID3D12PipelineLibrary` serialized `LoadComputePipeline` (7.7s lock stalls even on sampler-free shaders); reverted library default, kept dedup + decay |
| 08:24–08:34 | `n5-c1b-1/2` | wip | `cc76492` | `proton`, `WINEFSYNC=1` | 4.41 (4.41–5.25) | 5.84 (5.84–6.07) | refined | Root-sig dedup + `slow-pipelines.txt` decay + loading worker burst (without library lock); still saw +64..104 MB GLCache growth from non-deterministic `CreateRootSignature` thread order |
| 08:38 | `n5-c1c-warm` | c1c | `cc76492` | `proton`, `WINEFSYNC=1` | 4.93 | 6.52 | warm-up | Recorded 248 unique static-sampler root signatures into `static-roots.bin` (79 KB) |
| 08:43–08:51 | `n5-c1c-1/2` | `fbd4fc6` | `cc76492` | `proton`, `WINEFSYNC=1` | 4.77 (4.77–11.28) | 6.54 (6.54–6.89) | kept | Primed all 248 static-sampler root signatures in cache order before workers start: all 2,431 early pipelines finished in 37–44s (before Opening), 0.0 ms pipeline wait in `n5-c1c-2`, GLCache delta +18..36 MB (was +69..150 MB); +26.5% Opening / +13.1% Room worse-of-2; visuals verified |
| 09:13–10:07 | `n5-prof-spans2` + probes | `fbd4fc6` + spans | `fbd4fc6` | `proton`, `WINEFSYNC=1`, `LEONIDA_CARD_SPANS=1` | 4.34–5.96 | 6.18–6.87 | profile | 5-point GPU hardware timestamps proved `115–167 ms/f` GPU = `sync 24–39` (spikes `73`) + `steps 5–9` + `title 94–115` + `check 3–4`; BAR1 `send::Memory` + `SEND_CHANGED` cut `sync` 5x (`3–8 ms`), `FAULT_UNLOCKED` eliminated 316 locked faults/f, `noawake` and `BARRIER_TEST=both` had no effect |
| 10:33–10:42 | `n5-probe-vram` / `n5-c2c-2` | `6dc5838` | `fbd4fc6` | `proton`, `WINEFSYNC=1` | 4.64 (4.64–5.99) | 7.58 (7.58–8.05) | kept | Full VRAM placement for Room windows (95% / 12 GiB) + off-element views (`5510/5510` copies on VRAM, 0 in L0; shared buffers halved `1014 -> 502 MB`), AVX2 `send_changed` default, hybrid BAR1/L0 `send::Memory` + 256-thread scatter, default `LEONIDA_FAULT_UNLOCKED` + bulk alias `VirtualProtect`, async `land()` + no-drain `sweep()` (`20.3 -> 0.1 ms`); +15.9% Room worse-of-2 (peak segment 9.04 FPS), visuals verified |
| 11:32–12:08 | `n5-c3g-2` vs `n5-c3d-2` | wip | `6dc5838` | `proton`, `WINEFSYNC=1` | 4.76 vs 4.58 | 7.32 vs 7.98 | rejected | 4 KiB `CARD_COMPARE` cut readback `10.9 -> 4.2 MB` but increased disjoint copy runs `288 -> 385` and added ~11 ms/f GPU hash/compare cost; reverted cleanly |
| 12:57–13:10 | `n5-c4-1` / `n5-c4-2` | `5422a0e` | `6dc5838` | `proton`, `WINEFSYNC=1` | 4.77 (4.77–14.58) | 8.14 (8.14–8.52) | reverted | `leonida-shader` mega-batch on driver 595; later bisected as root cause of `Xid 109` on driver `580.178.04` and reverted cleanly |
| 23:00 | `n5-580-main-check` | `cc76492` | `cc76492` | `proton`, `WINEFSYNC=1`, drv `580.178.04` | 1.98 | 5.99 | baseline (580) | Cold warm-up on NVIDIA open `580.178.04`; seeded warm 580 cache |
| 23:07 | `n5-580-c2-check` | `6dc5838` | `cc76492` | `proton`, `WINEFSYNC=1`, drv `580.178.04` | 21.32 | 16.34 | reference (580) | Warm 580 cache; steady Room `21.5–22.75 FPS`, CPU-bound (`preparing 33 ms`, periodic guard convoys) |
| 23:30 | `n5-580-c8c-nodual` | `c8c` | `6dc5838` | `proton`, `WINEFSYNC=1`, `LEONIDA_DUAL_LANE_WAVE64=0` | 10.82 | 19.76 | ablation (580) | `c5` batched `GATHER_COPY` + `c7` indexed `CARDED` / batched `probe_skip` + `c8a` `COPY_RUNS` / parallel-reduced `CARD_COMPARE_LIST`; steady Room `26.17–27.22 FPS` |
| 23:33 | `n5-580-c8c-dual-1` | `c8c` | `6dc5838` | `proton`, `WINEFSYNC=1`, drv `580.178.04` | 11.52 | 20.20 | warm-up (580) | First run with `LEONIDA_DUAL_LANE_WAVE64` in `shader_cache::KEYED` (0/2724 cache hits); steady Room hit `29.48–30.06 FPS` cap; visuals verified |
| 23:44 | `n5-580-c8c-dual-2` | `c8c` | `6dc5838` | `proton`, `WINEFSYNC=1`, drv `580.178.04` | **21.73** | **29.50** | kept | Warm 580 cache (`hits=2724 misses=3`); Room `29.50 FPS` (`33.9 ms/f`, 0 frames > 100 ms); Opening `21.73 FPS` (`46.0 ms/f`); visuals verified |

## Tried and Failed

*(Carried forward from `n4-` and `n5-` — do not repeat without new evidence: `5422a0e` (`c4`) shader bundle (triggered `Xid 109` on driver `580.178.04`), `slow_limit` 4->12 (`n4-c3-1`), scoped native enhanced barriers + indirect UAV dedup bundle (`n4-c4-1`), `LEONIDA_CARD_ALL=1`, `n4-probe-nodh`, locked faults, `LEONIDA_FAST_CORES=3`, direct WC descriptor heap writes, `LEONIDA_BARRIER_TEST=both`, deferred soft views / copy-beside, `LEONIDA_LATE_WAIT_LISTS=768` (`n5-c2-1`), `LEONIDA_CARD_AWAKE=0`, `WRITE_COMBINE` L0 staging, `LEONIDA_RELAY_COPY=0`, 4 KiB `CARD_COMPARE`.)*
