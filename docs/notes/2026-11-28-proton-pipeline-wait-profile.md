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

No gameplay run was made for this consolidation, as requested. Earlier measurements in
this note cover the wait-cap comparison, not this complete combination. Authored configuration
tests check exact equivalence to the full individual-profile list on NVIDIA, non-NVIDIA
and unknown adapters, every component's explicit override, unchanged automatic defaults,
local catalog ordering and invalid preset names. Runtime implementation is unchanged.
