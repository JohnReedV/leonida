# P-9: opt-in Proton pipeline-wait profile

On the tested Proton runtime, seven pipeline compiler workers overflow their stacks and
leave their pipelines pending. The uncapped renderer keeps spending its half-second frame
wait budget on those same pipelines. The existing `LEONIDA_PIPELINE_WAIT_CAP_MS` switch
limits the accumulated wait for each pipeline; `proton-pipeline-wait` selects 5000 ms.

This is an opt-in workaround, not a shader-compiler repair. Compilation continues in the
background, and a pipeline is used normally as soon as it completes. Screen passes retain
their separate longer wait budget. A legitimately slow pipeline can miss draws after its
allowance is exhausted, so this profile is not automatic on any card or operating system.

## Gameplay comparison

Measured on 2026-11-28: Core i9-14900KS, 64 GB RAM, RTX 5090, NVIDIA 580.173.02,
Pop!_OS 22.04, Proton 11.0, Series X, 3840 x 2160 swapchain. Both settings use the same
current-main executable (`30ab54a`), cloned initial save and translation caches, `nvidia-swap`,
bounded code tables, readback ordering and wave64 groups. The runtime is the previously
playtested local vkd3d-proton `ec20719452e916b` build with its separate custom-heap repair and
passive fence observer. Descriptor QA is off. These results do not cover stock Proton,
other vkd3d versions, other cards, or the open world.

The fixed sample is 400 frames in the first gameplay room, from world-relative frame 600
to 1000, before scripted movement. FPS is 400 divided by elapsed time between those completed
captures. Logs and images remain private and outside the repository.

| Run | Cap | Sample seconds | FPS | Median recorded pipeline wait per frame |
|---|---:|---:|---:|---:|
| Initial control | Off | 109.019 | 3.67 | 500.1 ms |
| Initial candidate | 5000 ms | 54.862 | 7.29 | 0.0 ms |
| Packaged-profile repeat | 5000 ms | 55.917 | 7.15 | 0.0 ms |

Both runs retain seven pending pipelines. The control drops 338-352 draws per recorded frame
without a pipeline, versus 336-353 for the candidate. Both report the same seven compiler
worker stack overflows; the profile does not fix them. Both reach the first room and respond
to scripted movement and camera input, verified by inspecting captures before and after input.
The matching stationary views show the same room, character and window; existing dark or
missing surfaces remain. This is not a claim of correct rendering or smooth gameplay.

## Use and checks

Add `proton-pipeline-wait` to the existing `[graphics].profiles` list in `leonida.toml`, keeping
other selected profiles, then launch normally. Remove it (and `proton`, if selected) to restore the default unlimited
per-pipeline wait. An explicit `LEONIDA_PIPELINE_WAIT_CAP_MS=0` also overrides the profile.

The packaged-profile repeat uses commit `891dc70`, selects the profile through the catalog
without an environment override, resets the save, and reuses the first run's caches. It again
reaches the same room with seven pending pipelines and no recurring pipeline wait.

All 22 graphics-settings tests pass, including the new regression for opt-in selection,
composition with the code-table profile and an explicit zero override. The complete Linux
core suite has 57 passes and one existing settings-file lock assertion failure, reproduced
on the unchanged baseline settings code. The Windows diagnostics executable builds and
the asset-policy check passes. Neither initial run creates or changes a crash report or
reports device loss.

## Unified Proton preset

`profiles = ["proton"]` selects all current active opt-ins from this Proton work, including
#135 and #120. It remains an explicit choice; ordinary automatic defaults are unchanged.
Catalog entries declare membership through `presets`. Selection retains catalog order,
applies each entry once, and respects its adapter matcher. Explicitly naming an individual
profile still bypasses that matcher for troubleshooting. Environment, saved settings and
TOML overrides keep their existing precedence; local catalog entries can join the preset.

| Work | Preset behavior |
|---|---|
| #135 overlapping physical-page writes | `proton-page-writes`: `LEONIDA_PAGE_WINDOW_LOCK=1` |
| #120 integer volume correction | `proton-uint-images`: `LEONIDA_UINT_IMAGES=1` |
| #137 bounded code tables | `nvidia-code-tables`: `LEONIDA_CODE_TABLE_CHUNKS=1`, NVIDIA only |
| #142 cumulative pipeline waits | `proton-pipeline-wait`: `LEONIDA_PIPELINE_WAIT_CAP_MS=5000` |
| Existing NVIDIA tuning | `nvidia-swap`, NVIDIA only; original individual selection still works |
| #68/#78 legacy readback ordering | `readback-order` retained for compatibility; the current renderer has no reader for its switch |

The old `LEONIDA_WAVE64_GROUPS`, `LEONIDA_HEAP_READINESS` and
`LEONIDA_DSTORAGE_PERSISTENT_VIEW` paths have no consumers in the current source either.
Adding their old environment variables would not restore them. Unconditional fixes need
no profile setting. Closed loop/masked-buffer experiments (#138/#141), diagnostics,
frame generation and private vkd3d patches are not incorporated. DLL selection remains
with the existing Linux launcher and its `--vkd3d-dir` argument.

The preset includes the components' tradeoffs. The overlap guard can reduce throughput;
the integer-image correction has not resolved the visible artifacts; the wait cap can
miss slow-pipeline draws; NVIDIA tuning can change rendering. AMD, Intel and unidentified
adapters receive only the non-NVIDIA members and remain unmeasured. All member profiles
are also selectable individually. Setting a component's environment variable explicitly
to zero overrides its enabled value, including the page guard and wait cap.

The consolidation initially had configuration-only validation. The combined-preset
gameplay check below now covers the full selection; the earlier measurements above
remain the wait-cap comparison. Authored configuration
tests check exact equivalence to the full individual-profile list on NVIDIA, non-NVIDIA
and unknown adapters, every component's explicit override, unchanged automatic defaults,
local catalog ordering and invalid preset names. Runtime implementation is unchanged.

## DXVK adapter identification

Combined-preset validation found DXVK reporting the RTX 5090 with AMD's PCI vendor ID
while keeping the NVIDIA adapter name. That prevented both NVIDIA members from matching.
The graphics adapter bridge now recognizes this specific hidden-NVIDIA description before
resolving profiles. Other vendor IDs and AMD-named adapters keep their normal classification.
A regression compares the full preset under the real and hidden IDs and checks unrelated
adapter names. Runtime startup then confirmed selection of every intended preset member.

## Combined-preset gameplay validation

On 2026-11-28 (local date), the same RTX 5090 system and patched Proton runtime described
above ran commit `4703716` with only `proton` selected. Component environment overrides
were omitted and saved graphics settings were ignored, so runtime startup confirmed all
preset members. Each run reset the same initial save. Diagnostics, silent audio, offline
execution and the private display matched the earlier runs. The integer-image path's
translation cache was warmed before play: 25,760 translated, 225 unsupported.

| Configuration | 400-frame sample seconds | FPS | Median recorded pipeline wait |
|---|---:|---:|---:|
| Earlier individual selection, two completed runs | 54.862 / 55.917 | 7.29 / 7.15 | 0.0 ms |
| Combined preset, reused native cache and quiet host | 56.367 | 7.10 | 0.0 ms |

All samples are the stationary first room, world-relative frames 600 through 1000.
The quiet repeat had no concurrent build, separate shader warm-up or other test run.
A read-only workspace Git scan was found using about one CPU core during investigation;
matching scans were temporarily paused during the repeat and resumed afterward.
The earlier combined run was excluded from performance results because its background
workload was not controlled. Its captures are used only for visual and input validation.
The earlier references were reused,
not rerun under the quiet-host controls. The 7.10 FPS result is 0.8-2.7% below those references;
it supports retained first-room performance, not a universal no-regression guarantee.

The quiet sample retained seven pending pipelines, 340-350 dropped draws and 4,885-5,051
recorded draws per frame. Both combined runs had the same seven compiler-worker stack
overflows as the earlier references. Neither produced new/changed crash or dump files,
panics or device-loss reports. The initial run lasted about 10 minutes 51 seconds and
continued through world+1500; the quiet run lasted about 8 minutes 18 seconds through
world+1000. Both were stopped by the controller after their completed captures.

Stationary captures retain the character, window and room surfaces seen in the earlier
reference; no new washout or gross missing geometry was observed. Existing dark/missing
surfaces remain. After the initial combined run's stationary sample, scripted movement
changed the character's position and camera input rotated the view, verified in captures.
This is observed gameplay, not a loading-screen or draw-count-only pass. It does not cover
the open world, long sessions, other GPUs, or stock Proton. All owned test processes and
temporary audio sinks were removed. No component was disabled to obtain the quiet result.

All 26 graphics configuration tests pass, including hidden-NVIDIA selection; core strict
Clippy, the Windows diagnostics build, and the repository asset-policy check also pass.
