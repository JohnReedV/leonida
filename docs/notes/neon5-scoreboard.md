# Neon5 Performance Scoreboard

**Current best (`n5-` / `n4-` official runs, worse of 2)**:
- Prior `n4-` best on `85a263e` (pre-merge, overnight idle host): **Opening 3.99 FPS** (`n4-c2-1/2`: 8.65 / 3.99; `d181aa0` `n4-c1-1/2`: 8.14 / 8.36) / **Room 8.17 FPS** (`n4-c2-1/2`: 8.17 / 8.38)
- Post-merge `cc76492` baseline (`n5-base-1/2`, warm shader/vkd3d cache): **Opening 3.77 FPS** (3.77 / 3.79) / **Room 5.78 FPS** (6.33 / 5.78)
- Current `n5-` best (`n5-c4-1` / `n5-c4-2`, Change #4: `leonida-shader` mega-batch — exact 3-state CFG `lds_no_meet`, workgroup-uniform `BAR.SYNC` + dedicated uniform exchange slot in `pairs` shaders, `s_lshl{1..4}_add_u32` / `v_lshl_add_u32` `dynamic_shift` + `RootType::Constants` base fix + direct root descriptor lowering off `SLOT_MEMORY`, and `MED3 | LEGACY` on all DXIL hosts): **Opening 4.77 FPS** (4.77 / 14.58) / **Room 8.14 FPS** (8.52 / 8.14, peak segment 9.20 FPS)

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
| 12:57–13:10 | `n5-c4-1` / `n5-c4-2` | c4 | `6dc5838` | `proton`, `WINEFSYNC=1` | 4.77 (4.77–14.58) | 8.14 (8.14–8.52) | kept | `leonida-shader` mega-batch: exact 3-state CFG `lds_no_meet`, workgroup-uniform `BAR.SYNC` + dedicated uniform exchange slot in `pairs` shaders, `s_lshl{1..4}_add_u32` / `v_lshl_add_u32` `dynamic_shift` + `RootType::Constants` base fix + direct root descriptor lowering, `MED3 \| LEGACY` on all DXIL hosts; +7.4% Room worse-of-2 (`8.52 / 8.14`, peak segment 9.20 FPS), Opening 14.58 FPS when driver GLCache hits (1.9s early pipeline load), preparing `91 -> 71 ms/f`; visuals verified |

## Tried and Failed

*(Carried forward from `n4-` and `n5-` — do not repeat without new evidence: `slow_limit` 4->12 (`n4-c3-1`), scoped native enhanced barriers + indirect UAV dedup bundle (`n4-c4-1`), `LEONIDA_CARD_ALL=1`, `n4-probe-nodh`, locked faults, `LEONIDA_FAST_CORES=3`, direct WC descriptor heap writes, `LEONIDA_BARRIER_TEST=both`, deferred soft views / hot500 / copy-beside, `LEONIDA_LATE_WAIT_LISTS=768` (`n5-c2-1`), `LEONIDA_CARD_AWAKE=0`, `WRITE_COMBINE` L0 staging, `LEONIDA_RELAY_COPY=0`.)*
