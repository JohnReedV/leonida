# P-9: Proton startup compiler and GPU-wait corrections

Status: the production runtime completes the unskipped opening and a
1,500-world-frame first-room run without the pipeline wait cap, enlarged stacks,
or descriptor QA. Movement and camera response were verified. A second run through
the repository launcher completes 1,000 world frames with the intro visible.
P-9 remains open: these runs do not reach steady 30 FPS.

## Native compiler

The old runtime overflowed seven native pipeline workers inside recursive dominator
analysis. Increasing their stacks from 2 MiB to 16 MiB did not fix it. The correction
is the updated native compiler: vkd3d-proton
`71cae091b06571e51446cf2a937f0b04c237c04d`, with dxil-spirv
`b540c8a2484eecc7c2155994c806bbd8a8706f41`. It removes the legacy structurizer.
The old runtime was vkd3d-proton `ec20719452e916baa2b9e69f33f18de4561a8313`.
Both are from [vkd3d-proton](https://github.com/HansKristian-Work/vkd3d-proton).

That update alone still reached the native GPU-wait guard. Descriptor QA narrowed
the difference: excluding every real shader from instrumentation still failed;
instrumenting only the compute shader implicated by the dispatch diagnostic passed
1,200 world frames with no reported descriptor faults and a visible camera response.

The compiler already sinks resource handles into their access blocks for QA.
Running that analysis without QA fixes the tested execution failure. DXIL handle
creation can precede the branch containing its resource access; the previous native
translation loaded the Vulkan descriptor before that branch. The corrected path
materializes it in the blocks that actually use it, retaining the existing
conservative-use checks. It does not add QA checks, suppress dispatches, or change
the native-wait guard. The exact driver-level reason that the original generated
code stalled has not been established by a fault report.

The [native runtime source patches and authored regression](../../native-runtime/README.md)
make this reproducible without game inputs. The HLSL regression fails its structural
check on the pinned compiler before the patch and passes afterward. Both SPIR-V
outputs validate. A private corpus of 1,053 compute inputs passes on the corrected
compiler, including all seven earlier stack-overflow cases.

The tested DLL pair also retains the existing custom-heap allocator repair.
Earlier diagnostic comparisons included a passive fence observer that only queries
counters. The production runtime and source patches omit that observer. This is
not a test of an unmodified upstream runtime.

### Compiler cache revision

The handle patch must also change `vkd3d_shader_get_revision`. Patching a checkout
leaves its upstream Git revision unchanged, and that runtime explicitly does not
use a dirty-tree identifier for cache invalidation. An unchanged shader-interface
key accepts pipeline entries produced by the old compiler. Those entries can use
the old shader when the driver still has it. When the driver lacks the identifier,
compilation falls back, but the existing entry is not replaced: the same pipeline
can compile again on every launch.

The runtime patch increments the internal compiler revision, which participates
in the shader-interface key checked by both the application library and the
runtime's disk cache. This makes the old entries incompatible automatically.
It does not disable caching or require a manual cache deletion. The production
upgrade run rejected both old caches automatically and rebuilt their entries.
The opening then showed characters, buildings and foliage instead of the previous
white, incomplete image. This is an observed before/after result, not proof that
every previous rendering defect had the same cause.

The Linux launcher also keeps NVIDIA driver binaries beside the native pipeline
cache in its external state directory, with a bounded 10 GiB default capacity.
An explicit driver cache size remains honored. The shared Steam cache replay had
about 740 identifier misses and one hit during loading. With the dedicated cache,
the final launcher replay recorded 2,190 successful identifier reuses and no
identifier fallback failures; 19 newly encountered graphics variants had no
identifier. This is separate from Leonida's DXIL cache (2,693 hits, zero misses).
These are sequential startup diagnostics, not a controlled FPS benchmark. The
NVIDIA variables have no effect on other vendors; those vendors were not measured.

## Inactive-lane reads

Selecting an old register value after a load does not prevent an inactive console
lane from accessing memory. `LEONIDA_BUFFER_LOAD_GUARDS=1` guards ordinary typed and
raw buffer loads at the access and retains inactive register values. Descriptor
calculations remain outside the guard because lane selection can require group
barriers. Explicit-format loads are unchanged. The switch keys the shader cache
and remains off unless selected.

Classified float/uint volume loads now use the existing EXEC guard, as their stores
already did. This path requires the existing `LEONIDA_UINT_IMAGES=1` switch.
Together the guards removed 107 descriptor-type reports in the paired private
first-room QA comparison. Guards alone did not fix the later GPU wait.

Authored structural regressions check the access guards before and after
optimization. On the tested GPU, 18 volume shaders pass the Microsoft validator
and 36 hardware cases pass; the typed-buffer hardware regression also passes.
The shader suite passes 229 tests with two ignored.

## Preset and validation

The `proton` preset no longer selects `proton-pipeline-wait`; that profile
remains an explicit fallback for older runtimes. NVIDIA adapters also select the
new `proton-buffer-exec` component. Other vendors do not receive that new switch.
The configuration regression fails before these changes and passes afterward;
all 27 graphics-setting tests pass, including vendor gating and explicit overrides.
A profile cannot install or patch the native DLL pair.

Hardware: Core i9-14900KS, 64 GB RAM, RTX 5090, NVIDIA 580.173.02, Pop!_OS 22.04,
Proton 11.0, Series X at 3840 x 2160. The task branch was fast-forwarded to main
`5d7cacf82a4724403a9fe0072b0a067dfb57aa27` and rechecked against upstream during
validation. Native Windows, other GPUs and later gameplay remain untested.

The earlier handle-placement comparison created all seven formerly failing
pipelines, recorded zero stack overflows and reached 1,500 world frames. It passed
the unchanged 1,500 ms native-wait guard, with shader dumping enabled.

The final production runtime has no descriptor QA, shader dumping, or fence
observer. It passed a 1,500-world-frame run with camera and movement input, then a
1,000-world-frame cached replay through the exact repository Linux launcher. Both
used the normal `proton` preset and a 900-second hard timeout; neither used the
pipeline-wait cap or enlarged stacks. Neither produced a new crash report or device
loss. The replay reached its first world frame at 21:37:45 UTC on November 29 and
its configured endpoint at 21:40:45. Private frame checks at world +2, +6, +30, +80
and +1,000 show the opening and first room correctly visible. Native wait latency
cannot be asserted for these observer-free runs.

The upgrade run's early intro samples were about 1.5–4.9 FPS; the cached replay's
settled room samples were about 6.6–7.2 FPS, with no pipelines still compiling.
The startup crashes, stalled submission and whiteout are corrected in this tested
configuration, but smooth 30 FPS playback is not established. Existing unsupported
pipelines and ray-tracing limitations remain. No general FPS improvement is claimed.

Disabling raw-access chains failed at a 1,804 ms native wait. A QA runtime with all
real shaders excluded from checks failed at 1,905 ms. Larger stacks, slot eviction
changes, and the compiler update alone also failed to establish gameplay. Those
experiments are not part of the fix. Inputs, shaders, logs, recordings and pictures
remain outside the repository.

## Repository checks

Both strict workspace Clippy configurations pass for the Windows target, including
all targets and all features. Cross checks use `cargo xwin` and
`blake3/prefer_intrinsics` for the local toolchain. Shader tests pass 229 cases
(two ignored), and all 27 graphics-setting tests pass. Asset policy, shell syntax
and staged whitespace checks pass. The ordinary full suite cannot compile on
Linux: unchanged loader code references Windows-only modules. The core suite also
has an unchanged Linux lock-file expectation failure. Both failures were reproduced
from the exact main revision above; native Windows CI is the full-suite authority.

## Base-versus-branch FPS comparison

One measured game run per build on November 29, after a separate cache warm-up,
using the RTX 5090 configuration above at 3840 x 2160. The base is main
`5d7cacf8`; the tested PR code is `20d5c6c6`. Both use the same corrected native
runtime, Linux launcher, starting save and unskipped opening, with their own normal
`proton` preset. This isolates Leonida code and preset changes; the native compiler
startup comparison is documented separately above.

| Build | First-room median FPS | Median frame time | Samples |
|---|---:|---:|---:|
| Base main | 6.9 | 144.4 ms | 11 |
| PR code | 7.4 | 135.4 ms | 10 |

The matched window is world +600 through +1,000, at the same first-room viewpoint,
with no movement and zero pipelines compiling in either sample. Both completed
1,000 world frames without a new crash report, stack overflow or device loss.
Private frame checks confirm the same room and camera position, with idle animation
differences. No local build or test ran alongside these measurements.

For completeness, elapsed-frame rates over the early opening's world +2 through
+80 were 4.14 FPS on main and 3.46 FPS on the PR. The moving cutscene cameras
were not synchronized, so that span is not a matched-scene performance comparison.
Only one measured run per build was requested; repeatability is untested. These
figures complete the before/after comparison and do not establish smooth 30 FPS.
