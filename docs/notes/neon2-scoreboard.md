# Neon2 Performance Scoreboard

**Current best (same-boot, post-reboot, `n2-` runs)**: none yet — paused during Step 1 re-baseline while the PCIe link issue is addressed (`n2-main-1`: Opening 1.25 FPS / Room 4.42 FPS; `perf/25fps` tip `6d47517` built as `n2-tip-6d47517.exe`, not yet benched).

**Goal**: Smooth, consistent >= 25.0 FPS in both Opening (`world +2..+80`, 78 frames) and First Room (`world +600..+1000`, 400 frames) at native 3840x2160 internal render on the 320x180 nested display harness (`LEONIDA_PROFILE=proton`, `WINEFSYNC=1`, fresh state dir per run with `cache` + `gpu-cache` from `perf-comb1-warm` and `data` + `prefix` from `copy-watch-base`).

## Hardware & Environment (current boot `0`, since 2026-11-30 14:10 PT)

- **CPU**: Intel Core i9-14900KS (8P/16E, 32 threads), `performance` governor/EPP, Linux `6.17.9-76061709-generic` (Pop!_OS 22.04)
- **GPU**: NVIDIA GeForce RTX 5090 (32 GiB), driver `595.104.02`, Proton 11.0 + shipping native `vkd3d-proton`/`dxil-spirv`
- **PCIe Link & AER Findings (root port `0000:00:01.0` `[8086:a70d]` -> GPU `0000:01:00.0` `[10de:2b85]`)**:
  - **Capability**: Max Gen5 x16 (`32.0 GT/s`, width `16`, both host and device).
  - **Idle**: `2.5–5.0 GT/s` (Gen1/Gen2) x16 in P8, briefly `16.0 GT/s` (Gen4) x16 in P0/P5. `RxErr` on `0000:00:01.0` climbs continuously while idle (~1/s, ~56/min; `16,981` at 19:16 PT -> `16,982` 15 s later -> `17,129` at 19:24 PT). GPU endpoint `0000:01:00.0` shows `0` `RxErr`, `0` replays, `0` non-fatal/fatal errors; all errors are Physical Layer `RxErr` at root port `0000:00:01.0`.
  - **Under load (`n2-main-1`, 762 samples @ 500 ms, 617 active >=50% GPU util)**:
    - Link **never reached Gen5**: `616/617` active samples at **Gen4 x16** (`16.0 GT/s`), `1/617` dipped to **Gen2 x16**, `0` at Gen5.
    - `RxErr`: `17,129 -> 17,658` (**+529** over ~6.5 min, **~81/min**).
    - GPU clocks/power: `P0`, median `2895 MHz` graphics (max `2902 MHz`), `14001 MHz` memory, median `130.1 W` (max `142.8 W`, vs ~195–203 W on pre-reboot `base-real-1`).
  - **Under load (`n2-main-2`, 640 samples @ 500 ms, 516 active >=50% GPU util, stopped early)**:
    - Link **never reached Gen5**: `515/516` active samples at **Gen4 x16**, `1/516` dipped to **Gen2 x16**, `0` at Gen5.
    - Sysfs `/sys/bus/pci/devices/0000:01:00.0/current_link_speed` (318 samples @ 1 s): `313` at `16.0 GT/s PCIe`, `4` at `5.0 GT/s PCIe`, `1` at `2.5 GT/s PCIe`, `0` at `32.0 GT/s PCIe`.
    - `RxErr`: `17,671 -> 18,130` (**+459** over ~6 min, **~77/min**).
    - CPU telemetry (318 samples @ 1 s): package temp median `80.0 C` (max `100.0 C`, 21 samples >=95 C), P-core0 median `5492 MHz`, E-core16 median `4300 MHz`, `package_throttle_count` `18,785 -> 20,631` (+1,846 events / +11.6 s).
  - **Cross-boot journal correlation**:
    - `boot -2` (Nov 26 21:20 – Nov 30 11:58 PT, kernel `6.17.9`, driver `580.173.02`): only **2 `RxErr` total over 3.5 days**; `base-real-1` achieved Opening 5.33 FPS / Room 14.53 FPS (`mapped` wait 12.8 s, `waiting for flights` 8.0 ms, GPU ~195–203 W).
    - `boot -1` (Nov 30 12:04 – 14:09 PT, **same kernel `6.17.9` and same driver `580.173.02`**): `RxErr` storm started 15 s after boot (**5,548 `RxErr` in 2 h**), and `p2-base-1` already slowed ~3.5x (`mapped` wait 43.3 s) *before* upgrading to driver `595.104.02`. No DMI/BIOS/Memory/BAR1/IOMMU/CPU kernel-init diffs appeared between `boot -2` and `boot -1`.
    - `boot 0` (Nov 30 14:10 PT – present, kernel `6.17.9`, driver `595.104.02`): `RxErr` storm continues (`18,130+` in ~5.5 h); `w0-base` (identical SHA-256 binary to `base-real-1`) dropped to 1.11 / 4.89 FPS, and `n2-main-1` measured 1.25 / 4.42 FPS.

## Runs

| Time (PT) | Run | Commit | Base | Env / Flags | Opening FPS | Room FPS | Status | Notes |
|---|---|---|---|---|---:|---:|---|---|
| 19:24 | `n2-main-1` | `8c5d7c5` | `origin/main` | `proton`, `WINEFSYNC=1` | 1.25 (801.4 ms/f) | 4.42 (226.3 ms/f) | baseline | `exit=0`, `first_world_frame=1875`; `mapped` 31,964 ms (max 216.1 ms); `waiting for flights` 69.3 ms; Gen4 x16, `RxErr` +529 (`17,129 -> 17,658`) |
| 19:33 | `n2-main-2` | `8c5d7c5` | `origin/main` | `proton`, `WINEFSYNC=1` | 1.39 (720.2 ms/f) | 4.29* (232.9 ms/f) | stopped early | Stopped at world `+840` (240/400 Room frames) on user pause request; Gen4 x16, `RxErr` +459 (`17,671 -> 18,130`); CPU pkg median 80 C (max 100 C) |

*Note*: `perf/25fps` tip (`6d47517`) was built (`n2-tip-6d47517.exe`) and is ready to bench once the PCIe issue is resolved; no runs were started on it before pausing.

## Reference Historical Runs (not same-boot comparable where noted)

- Pre-reboot (`boot -2`, driver `580.173.02`, 2 `RxErr` in 3.5 days): `base-real-1` Opening 5.33 / Room 14.53 FPS; `ab-soft1-cand` Opening 19.78 / Room 17.41 FPS.
- Post-reboot (`boot 0`, driver `595.104.02`, `RxErr` storm active): `w0-base` (same binary SHA-256 as `base-real-1`) Opening 1.11 / Room 4.89 FPS; `batch5b` (`6d47517` + `LEONIDA_TIMELINE`) Opening 8.91 / Room 7.52 FPS (single run).
- Observation for next session: `vkd3d-proton` keys its disk pipeline cache on the executable basename (`vkd3d-proton.<exe>.cache`); runs using unique exe names miss `perf-comb1-warm`'s `vkd3d-proton.paired-base.exe.cache` and flush ~741 PSOs on startup (observed in `batch5b`).

## Tried and Failed

*(None yet — paused during Step 1 baseline.)*
