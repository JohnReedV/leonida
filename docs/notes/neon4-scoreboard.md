# Neon4 Performance Scoreboard

**Current best (`n4-` runs, worse of 2)**:
- Change #2 (merged `card_before` sync + enhanced barrier filter + drop post-clamp UAV barrier): **Room 8.17 FPS** (122.3 ms/f) [range: 8.17–8.38] / Opening **8.65 FPS** (`n4-c2-1`, 131–147 ms pipeline wait) & **3.99 FPS** (`n4-c2-2`, 501 ms cold-cache pipeline wait)
- Change #1 (`d181aa0`, host-RAM `send::Memory`): **Opening 8.14 FPS** (122.8 ms/f) / **Room 6.46 FPS** (154.7 ms/f) [range: Opening 8.14–8.36, Room 6.46–7.20]
- `perf/25fps` tip baseline (`6d47517`): **Opening 3.77 FPS** (265.2 ms/f) / **Room 5.06 FPS** (197.4 ms/f) [range: Opening 3.77–3.88, Room 5.06–6.67]
- `origin/main` baseline (`8c5d7c5`): **Opening 1.10 FPS** (905.6 ms/f) / **Room 4.03 FPS** (248.0 ms/f) [range: Opening 1.10–1.75, Room 4.03–4.05]

**Goal**: Smooth, consistent >= 25.0 FPS in both Opening (`world +2..+80`, 78 frames) and First Room (`world +600..+1000`, 400 frames) at native 3840x2160 internal render on the 320x180 nested display harness (`LEONIDA_PROFILE=proton`, `WINEFSYNC=1`, fresh state dir per run with `cache` + `gpu-cache` from `perf-comb1-warm` and `data` + `prefix` from `copy-watch-base`), proved with >= 3 consecutive runs and verified visual correctness.

## Hardware & Environment (fresh boot at ~19:50 PT, 2026-11-30)

- **CPU**: Intel Core i9-14900KS (8P/16E, 32 threads), `performance` governor/EPP, Linux `6.17.9-76061709-generic`
- **GPU**: NVIDIA GeForce RTX 5090 (32 GiB VRAM, 32 GiB BAR1), driver `595.104.02`, Proton 11.0 + shipping native `vkd3d-proton`/`dxil-spirv`
- **Host telemetry note**: Root port `0000:00:01.0` PCIe AER `RxErr` continues incrementing under load (`213` pre-run -> `1,037` after `n4-main-1` -> `2,466` after `n4-tip-2`); GPU power stays ~128–135 W median (max ~149 W), and CPU `package_throttle_count` reached `11,449` (`64.7 s` cumulative) across the 4 baseline runs.

## Runs

| Time (PT) | Run | Commit | Base | Env / Flags | Opening FPS | Room FPS | Status | Notes |
|---|---|---|---|---|---:|---:|---|---|
| 20:07 | `n4-main-1` | `8c5d7c5` | `origin/main` | `proton`, `WINEFSYNC=1` | 1.75 (571.5 ms/f) | 4.05 (247.2 ms/f) | baseline | `exit=0`, `fw=1889`; prep 259 ms (`flights` 110.5, `lists` 79.7, `card copies` 39.1); `mapped` 44,548 ms; `RxErr` 213->1037 |
| 20:14 | `n4-main-2` | `8c5d7c5` | `origin/main` | `proton`, `WINEFSYNC=1` | 1.10 (905.6 ms/f) | 4.03 (248.0 ms/f) | baseline | `exit=0`, `fw=1857`; prep 230 ms (`lists` 88.8, `card copies` 80.1, `flights` 26.1); `mapped` 32,979 ms; `rec` 797 ms |
| 20:22 | `n4-tip-1` | `6d47517` | `perf/25fps` | `proton`, `WINEFSYNC=1` | 3.77 (265.2 ms/f) | 5.06 (197.4 ms/f) | baseline (best) | `exit=0`, `fw=1237`; Opening: 425–500 ms `waiting for pipelines`, 666–1800 ms `guards` lock wait; Room: prep 177 ms (`card copies` 81.2, `lists` 38.0, `send` 21.5, `after` 30.8), `thin` 888 ms |
| 20:27 | `n4-tip-2` | `6d47517` | `perf/25fps` | `proton`, `WINEFSYNC=1` | 3.88 (257.6 ms/f) | 6.67 (149.9 ms/f) | baseline | `exit=0`, `fw=1209`; Room last segment `2169->2209` hit 9.62 FPS; prep 83–146 ms (`card copies` 23.9–53.4), `thin` 433–672 ms, `guards` lock wait 185–373 ms |
| 20:36 | `n4-prof-tl` | `6d47517` | `perf/25fps` | `proton`, `WINEFSYNC=1`, `LEONIDA_TIMELINE=55+190,4` | 9.20 (108.6 ms/f) | 6.72 (148.8 ms/f) | profile | `exit=0`, `fw=1177`; Room 4f trace: card 80.79 ms/f, `send::take` 23.8 ms (max 27.0), `VirtualProtect` 17.4 ms (max 5.49 ms/call), `leonida-list` 71–98% E-cores |
| 20:40 | `n4-prof-gpu` | `6d47517` | `perf/25fps` | `proton`, `WINEFSYNC=1`, `LEONIDA_GPU_TIMING=1` | 4.17 (239.5 ms/f) | 3.64 (274.6 ms/f) | profile | `exit=0`, `fw=1292`; sync timing: 705 global UAV barriers + 160 indirect clamps/f; top subs 47.4 ms (7 lists, `02384a60fda6f2d0`) & 65.4 ms (26 lists) |
| 20:57 | `n4-c1-1` | `d181aa0` | `6d47517` | `proton`, `WINEFSYNC=1` | 8.14 (122.8 ms/f) | 6.46 (154.7 ms/f) | kept | `exit=0`, `fw=1211`; L0 cached `send::Memory`: `send::take` 12.5–43.7 -> **2.11 ms**, VRAM 22.8 -> **20.9 GB**, card 99% busy |
| 21:01 | `n4-c1-2` | `d181aa0` | `6d47517` | `proton`, `WINEFSYNC=1` | 8.36 (119.6 ms/f) | 7.20 (138.9 ms/f) | kept | `exit=0`, `fw=1232`; L0 cached `send::Memory`: `send::take` **1.65 ms**, VRAM **20.7 GB**, card 94% busy; Opening +116% / Room +28% (worst-of-2) |
| 21:19 | `n4-c2-1` | c2 | `d181aa0` | `proton`, `WINEFSYNC=1` | 8.65 (115.6 ms/f) | 8.17 (122.3 ms/f) | kept | `exit=0`, `fw=1199`; merged sync list + barrier filter (689–705 -> 634/f) + drop post-clamp UAV (-161/f); `thin` 615 -> **390 ms**, Room +26.5% worst-of-2; `frame-2199.png` verified clean |
| 21:23 | `n4-c2-2` | c2 | `d181aa0` | `proton`, `WINEFSYNC=1` | 3.99 (250.4 ms/f) | 8.38 (119.4 ms/f) | kept (best Room) | `exit=0`, `fw=1211`; Room **8.38 FPS** (peak 8.92); `thin` **397 ms**, prep **82.7 ms**; Opening dip 100% cold-cache pipeline compile collision (`500.8 ms waiting for pipelines` at +57s) |
| 21:36 | `n4-c3-1` | c3 (reverted) | `85a263e` | `proton`, `WINEFSYNC=1` | 4.51 (221.7 ms/f) | 7.35 (136.1 ms/f) | reverted | `slow_limit` 4 -> 12/16 pipeline workers; cold-cache compile time 82–105 s -> 169.2 s, Room regressed vs 8.17 |
| 21:41 | `n4-prof-c2-gpu` | `85a263e` | `85a263e` | `proton`, `WINEFSYNC=1`, `LEONIDA_GPU_TIMING=1` | 9.77 (102.3 ms/f) | 4.33 (230.8 ms/f) | profile | GPU timing profile of c2; sum of 9,056 title GPU commands 79.6–94.1 ms/f (top single dispatch `02384a60fda6f2d0` 14.2 ms/f) |
| 21:48 | `n4-probe-nodh` | `85a263e` | `85a263e` | `proton`, `WINEFSYNC=1`, probe | 3.96 | 5.98 | probe (worse) | Env probe on c2 binary |
| 21:53 | `n4-probe-cardall` | `85a263e` | `85a263e` | `proton`, `WINEFSYNC=1`, `LEONIDA_CARD_ALL=1` | 3.73 | 4.73 | probe (worse) | VRAM went over budget |
| 22:07 | `n4-c4-1` | c4 (reverted) | `85a263e` | `proton`, `WINEFSYNC=1` | 3.86 (259.2 ms/f) | 8.12 (123.1 ms/f) | reverted | Scoped native enhanced barriers + indirect UAV dedup; `exit=0`; no gain vs c2 worse-of-two (3.99 / 8.17) |

## Reference Historical Runs (from `docs/notes/neon2-scoreboard.md`, not same-boot comparable)

- Pre-reboot (`boot -2`, driver `580.173.02`, 2 `RxErr` in 3.5 days): `base-real-1` (`8c5d7c5`) Opening 5.33 / Room 14.53 FPS; `ab-soft1-cand` (`26c1504` + `SOFT_VIEWS=1`) Opening 19.78 / Room 17.41 FPS.
- Post-reboot (`boot 0`, driver `595.104.02`, `RxErr` storm active): `n2-main-1` (`8c5d7c5`) Opening 1.25 / Room 4.42 FPS; `batch5b` (`6d47517` + `LEONIDA_TIMELINE`) Opening 8.91 / Room 7.52 FPS (single run).

## Tried and Failed

- **Change #3 (`n4-c3-1`, reverted)**: Raised `slow_limit` from 4 to 12 of 16 pipeline workers (`pipeline/make.rs`). Opening 4.51 / Room 7.35 FPS; regressed Room vs 8.17 and increased cold-cache compile time from 82–105 s to 169.2 s with 500 ms/f pipeline waits spilling into early Room.
- **Change #4 (`n4-c4-1`, reverted)**: Scoped native enhanced barriers + indirect UAV dedup across `list.rs`, `list/thin.rs`, `indirect.rs`, `indirect/batch.rs`, `host.rs`, `copystat.rs`, `draw.rs`. Opening 3.86 / Room 8.12 FPS (`exit=0`); no gain vs Change #2 worse-of-two (3.99 / 8.17).
- **Env probes on `85a263e`**: `n4-probe-nodh` (Opening 3.96 / Room 5.98) and `n4-probe-cardall` (`LEONIDA_CARD_ALL=1`, Opening 3.73 / Room 4.73, VRAM over budget). Both worse.
