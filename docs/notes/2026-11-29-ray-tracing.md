# R-1: restore the address, builder and traversal path

Independent implementation on main `5d7cacf8`, at the tester's request.
Computed descriptor addresses, structure building and exact traversal now run
in the tested intro and first room through the opt-in `ray-tracing` profile.
The room's active structures pass the integrity walk below. R-1 remains open
for streaming misses, broader lighting validation and frame-time cost.

PR #22 and its review identify relevant address-handling pitfalls, but its
older implementation is not being applied. Current main already decodes
acceleration-structure addresses for fixed descriptor tables; computed heap
addresses and the builder's exact wave behavior need fresh validation on this
renderer. Existing notes describe older renderer revisions and are evidence
to investigate, not proof of current behavior.

New behavior will remain behind an off-by-default switch during validation.
Tests use authored inputs. All game inputs, logs, captures and converted
shaders remain outside the repository. The completed comparison and its limits are at the end of this note.
Investigation and implementation are AI-assisted.

## Descriptor addresses

`LEONIDA_VIEW_ADDRS=1` appends two address words per slot to the existing
descriptor metadata buffer. A computed resource-heap descriptor load can
then obtain the same byte address as a fixed descriptor-table load. The host
writes both halves when a slot changes, including null and replacement views;
an out-of-range shader index reads zero. Off by default: the original 8 MiB
metadata allocation becomes 24 MiB per resource heap only when requested.

The SDK acceleration-structure location is already decoded correctly on
this base revision. An authored test now checks its union offset and byte
units independently of the decoder. Authored GPU tests exercise dynamic
selection, both address halves, the last slot, nulls and out-of-range indices.
Host tests cover clearing and reusing a descriptor slot in both switch modes.

On an RTX 5090, NVIDIA 580.173.02, i9-14900KS, 64 GB, Pop!_OS 22.04 and
Proton 11.0, the address shader passed validation and GPU readback; all 12
host tests selected by `address` passed. With strict wave lowering on this
32-lane host, the private traversal corpus emits 58/64 shaders with the switch
off and 61/64 with it on. The 58 common outputs are byte-identical. The three
remaining failures concern wave control (two wave64 programs and one wave32
program). These are compiler checks, not lighting or frame-rate measurements.

## Builder startup investigation

All 52 programs in the private builder library translate, validate and create
host pipelines on the same card. A diagnostic game launch created all 53
builder pipelines requested at runtime, but its first scene transition spent
about 30 seconds compiling them serially on a title thread. The title's
watchdog then terminated the run. The builder's all-or-none gate must remain;
compilation needs to start on the existing workers before that first dispatch.
The diagnostic used the Proton profile at 3840x2160 with builder quarantine
enabled and the ambient-light substitute disabled. It is not a valid FPS
sample or evidence that ray-traced lighting works.

With the builder enabled, pipeline creation now queues its stages on the
existing compilation workers during loading. The first dispatch still waits
for every stage and checks every result. The all-or-none gate and quarantine
are unchanged. All 15 pipeline-worker tests pass, including a new test that
checks early scheduling, completed failure and omitted stages.

Two subsequent diagnostic launches reached 80 world frames without a crash
or device loss, first with quarantine and then with normal builder readback.
The latter returned nonzero builder size results to title memory. These used
warmed caches and the descriptor change, before the exact traversal changes
below. Neither establishes correct lighting or cold-start reliability.

## Exact traversal waves

`LEONIDA_RT_WAVES=1` requires exact wave64 lowering for traversal programs
and permits the existing whole-wave control-flow transformation for them.
Other wave64 programs retain their existing retry policy. The switch is off
by default and respects an explicit `LEONIDA_WAVE_WIDE=0`.

For complete wave32 compute groups, numeric lane masks can include inactive
lanes. Their producers must execute with all lanes present: reconvergence at
a later join cannot recover mask bits lost along divergent incoming paths.
The compiler checks those producers, including phi inputs, and requests the
existing control-flow transformation when necessary. Partial waves retain
the previous refusal because their absent lanes cannot supply those bits.

An authored GPU regression checks complementary masks with and without an
empty-path branch at five lane counts. All 14 wave-control GPU tests pass on
the hardware above. With both new switches, the private traversal corpus
emits 64/64 programs. All 64 also pass DXIL validation and create pipelines
on the same RTX 5090 with the Proton code-table setting enabled. An initial
180-second validation harness timed out during compilation; a single batch
with a longer bounded timeout completed successfully.

The combined candidate completed a cold-cache launch and 80 world frames
with all 53 builder pipelines active, normal builder readback and no crash
or device loss. The intro was visible, but a private structure snapshot
contained damaged headers and implausible instance bounds. End-to-end
lighting and FPS remain unverified; shader and pipeline success do not
resolve that corruption.

Windows CI passed both clippy configurations and the GPU crate's tests, but
the two new shader GPU tests initially assumed a compatible device existed.
They now follow the surrounding tests' device-availability handling: validate
DXIL regardless, and report when GPU execution cannot run. The successful
hardware readbacks above were measured locally, not on the CI runner.

## Partial builder dispatches

Live before-and-after header checks found six damaged structures among 48
sampled in the first builder frame. Some were valid after their own unpacking
stages and damaged before a subsequent dispatch. The CPU headers remained
valid. These were diagnostic observations on the RTX 5090 and configuration
above, not an FPS sample.

The thread-counted dispatch path rounded wave64 work to complete host groups
but deliberately omitted its thread limit on 32-lane hosts: returning early
would strand the other half at a shared-memory exchange. As a result, the
builder's partial final wave counted and stored from extra lanes, including
stores into neighboring structures.

With `LEONIDA_RT_WAVES=1`, those spilled one-dimensional builder programs now
receive the dispatch count. Structuring distinguishes their initial EXEC
mask from an explicit all-lanes mask. The physical host lanes remain present
for exchanges; guest mask reads, saves, restores and stores use the initial
thread limit. The existing policies for other shaders and explicit guest
group barriers remain unchanged.

An authored GPU regression first failed because that dispatch limit was
missing. With the change, it checks nine counts around both host-wave
boundaries, numeric active-lane counts, a whole-wave reduction, and untouched
output beyond the active threads. All 15 wave-control tests passed on the
RTX 5090. The private builder corpus still emits 52/52 programs; 229 native
shader tests and both Windows-target clippy configurations also pass. A repeat
live diagnostic found no damaged header among 48 sampled structures (2,232
before-and-after samples), with all 53 builder pipelines active. Memory-page
misses remain; lighting and the longer gameplay run are still being checked.

The longer diagnostic completed 1,500 world frames with no stack overflow,
crash or device loss. The first room was visible, but the memory misses and
frame times still require investigation; this was not a formal FPS run.

An additional authored regression isolates explicit reactivation in a partial
wave32 dispatch: it enables all lanes, writes their thread IDs, restores the
initial EXEC, and reads lane 31 before storing only from the original lanes.
Early host returns cannot preserve that lane's value. The initial-mask path
therefore applies to wave32 builder dispatches too when `LEONIDA_RT_WAVES=1`.
The existing barrier exclusion and default-off behavior remain unchanged.
The regression fails on the previous implementation and passes all five thread
counts on the RTX 5090 with the change. All 16 wave-control GPU tests pass,
all 52 private builder programs still translate, and 229 native shader tests
and both Windows-target clippy checks pass. The combined candidate completed
80 world frames without a crash or device loss.

A later diagnostic recorded 96,317 header samples over 1,459 addresses on the
same RTX 5090. Initial builds were clean. Later invalid headers matched
addresses the title had reused; the nine CPU/GPU mismatch samples also matched
subsequent CPU contents. The earlier snapshot counted stale tracker records,
so those records do not establish another builder overwrite. Missing pages
and the structures actually referenced by traversal still need validation.

## Streamed replacements

A later trace found packed contents replaced at the same address with the
same version and allocation size. The old reuse check compared only those
first eight bytes. It could skip a whole-structure upload within its reuse
window, leaving the GPU's unpacked flag over newly streamed packed contents.

`LEONIDA_BVH_RELOAD=1` compares the complete fixed header. A changed header
forces the structure's bytes to be uploaded again, including words unchanged
on the CPU but modified by the GPU. Replacements of the same size keep their
pages, so the reload does not reset neighboring structures. The existing
reuse timeout remains; the switch is off by default.

An authored GPU test uploads a structure, changes its flag on the GPU to
represent unpacking, and replaces the CPU payload without changing version
or size. The previous code leaves the GPU flag unpacked and fails the
readback assertion. With the fix, the readback and all three memory tests pass
on the RTX 5090. The test also checks that unchanged input keeps its unpacked
GPU state between stages. Gameplay validation is in progress.

## Preliminary warm-cache comparison

One gameplay run each on main `5d7cacf8` and candidate `1daa982f`, on the RTX
5090 / NVIDIA 580.173.02, i9-14900KS, 64 GB, Pop!_OS 22.04 / Proton 11.0,
Series X at 3840x2160 with the Proton profile. Both used PR #155's launcher
and native wait fixes; neither included PR #156. Ambient substitutes were off.
The base left the builder off; the candidate enabled the three R-1 switches
and the builder. Neither run had concurrent local builds or GPU tests.

Completed capture timestamps give these rates:

| Interval | Main FPS / ms per frame | Candidate FPS / ms per frame |
|---|---:|---:|
| Opening, world frames 2-80 | 3.78 / 264.45 | 2.06 / 486.24 |
| First room, world frames 600-1000 | 5.22 / 191.46 | 3.29 / 303.75 |

The room cameras match; the opening cameras differ, so the opening figure is
not an exact scene comparison. No pipelines were compiling in either room
interval. Both completed 1,000 world frames without a stack-size override,
stack overflow, crash or device loss. The candidate's room captures show more
wall and bunk detail and less dark smearing, but some node bounds are still
wrong and page misses continue. These results do not establish correct
end-to-end lighting; FPS regresses with the additional R-1 work enabled.
R-1 remains open and this PR remains a draft.

The comparison above is preliminary. Further correctness work is in progress; the final
base-versus-branch measurement is deferred until the rendering fixes are complete.

## Geometry input preparation

A targeted early-world diagnostic on the RTX 5090 / NVIDIA 580.173.02,
3840x2160, found that 20 of 32 sampled triangle-unpacking dispatches had no
GPU directory entry for their vertex input at recording time. Their CPU
input was present. Nineteen of those dispatches produced a first triangle
with all vertices collapsed to one position. Seven referenced transforms
were also unmapped. This is a correctness diagnostic, not an FPS sample.

The root table itself was available. Preparing that table and later servicing
page faults cannot repair a one-time unpack that already consumed zeros.
`LEONIDA_BVH_INPUTS=1` prepares the ranges referenced by the builder's
structured geometry table before dispatch: vertices, indices, transforms,
and the console's compressed-format metadata. This is off by default.
The table uses the field layout of
[`D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC`](https://learn.microsoft.com/en-us/windows/win32/api/d3d12/ns-d3d12-d3d12_raytracing_geometry_triangles_desc),
with console formats handled by the builder. Upload allocations now retain
their requested extents so parsing does not continue into neighboring
allocations. Input ranges are bounded, and a dispatch whose inputs cannot
be prepared is withheld.

An authored GPU regression failed before this change because its indirect
inputs had no mappings. It now verifies GPU readback of non-page-aligned
inputs, compressed metadata before the vertex address, and vertex and index
data spanning multiple pages. All four memory tests pass on the RTX 5090.
Runtime verification of this change is in progress. Final FPS measurement
remains deferred until correctness validation is complete.

## Copies of address-based results

Small builder outputs can live in a 64 KiB address window distinct from the
ordinary buffer copy of the same title memory. An ordinary copy did not find
that window, so it could copy the CPU's old value at submission before the
GPU wrote the new result. A CPU destination with no host buffer also took
that path. Waiting for the submission afterward cannot repair this ordering.

`LEONIDA_BVH_COPIES=1` reads GPU-written address windows in ordinary buffer
copies and creates a host destination when needed, keeping the copy in GPU
command order and landing its result before completion is reported. The
lookup requires the entire range to map contiguously to the same window;
arena mappings are excluded. This switch is off by default.

An authored RTX 5090 / NVIDIA 580.173.02 regression wrote 36,864 on the GPU
after uploading 256, then copied the result in the same command list. Before
the fix the destination was 256. With the fix it is 36,864 for an existing
host buffer, a registered buffer with no host copy, and ordinary CPU memory.
The adjacent sentinel remains unchanged in each case. Gameplay correctness
validation is still in progress; this is not an FPS measurement.

## Geometry inputs changed within a frame

Geometry preparation used the general address-page scan, which checks a page
only once per frame. A transform written after that scan remained stale for
a later build in the same frame. The geometry path now compares its exact
input ranges again on each preparation, retaining neighboring GPU results
and sending only CPU bytes that changed. This remains part of the opt-in
`LEONIDA_BVH_INPUTS` path.

An authored GPU readback regression on the RTX 5090 / NVIDIA 580.173.02,
under Proton 11.0, prepares an identity transform, replaces it with a scale
and translation, then prepares another build without advancing the frame.
Before the fix the GPU still reads the identity matrix; afterward it reads
the replacement. All six address-memory tests passed. A subsequent 680-world-frame
run completed without a crash or device loss, but its room snapshot still had
five nonfinite active roots across three structures. This change alone does
not resolve the runtime bounds failure. The final branch benchmark remains
deferred, and unchanged main's existing measurement will be reused.

## Submission-time streamed bytes and mappings

The host can refresh upload staging before running a list's deferred host
callbacks. A streamed structure's reload then changed the arena's CPU bytes
after their staging refresh, leaving the first GPU build with old data.
Pages added by the reload also missed that submission's directory refresh.
With `LEONIDA_BVH_RELOAD=1`, the callback now updates the affected staging
ranges and new directory entries directly. It does not add a GPU wait or
invalidate refreshes of unrelated buffers.

An authored RTX 5090 / NVIDIA 580.173.02 regression records through the normal
address-memory preparation path, then completes a larger streamed structure
before submission. GPU readback failed with the old header before the data
fix. With only the data fix, the new page's GPU directory entry was still
zero. With both changes it sees the replacement header and the new mapping
in that first submission. All seven address-memory tests pass under Proton
11.0. Gameplay validation of this submission-order fix is in progress; no
final FPS or end-to-end lighting result is claimed yet.

Indirect geometry had the same boundary problem: preparing its pages at
recording did not pick up a transform completed before submission. An
additional authored GPU regression through the normal build-preparation path
read zeros before the fix and the expected scale and translation afterward.
`LEONIDA_BVH_INPUTS=1` now retains the validated input ranges and refreshes
arena-backed inputs at submission. Their CPU reads are declared to the copy
planner, and ordinary buffer inputs keep their existing shadow refresh.
All eight address-memory tests pass with these fixes combined on the same
RTX 5090 / NVIDIA 580.173.02 / Proton 11.0 setup.

## Multiword reads across separately mapped pages

The submission-order candidate completed the room run without a crash or
stack override, but three active roots in one structure still had nonfinite
bounds. Its stored triangle positions were finite. Two child links in an
internal node were zero, so the subsequent bounds pass read the structure's
header as a triangle.

A private stage capture located the corresponding four-word input eight
bytes before a 64 KiB title-page boundary. The normal run mapped those two
pages to nonadjacent GPU offsets. The instrumented run happened to place
them consecutively and produced correct links. The translator had resolved
only the first page, then read all four words from that GPU buffer.

With `LEONIDA_VIEW_ADDRS=1`, raw root-buffer loads, global loads through
root views, arbitrary-address global loads, and arbitrary-address scalar
loads now follow each page mapping when a multiword access crosses a page.
The common case retains one directory lookup and one vector load. Only
crossing lanes execute the extra reads; no GPU wait or CPU readback is added.

Four authored hardware regressions reproduced the stale-padding reads
before their fixes and pass afterward on the RTX 5090 / NVIDIA 580.173.02,
using Proton 11. The expanded checks cover 19 cases: two-, three- and
four-word reads, reads ending at or beginning on a page boundary, separate
GPU buffers with nonzero mapping offsets, and carry into the high address
word. Inputs are constructed by the tests, with no game-derived fixtures.
Native Windows CI passed workspace tests and both clippy configurations at
`f9e2b41c`. Local Windows-target clippy and repository policy passed too. A
broad local Proton shader-test sweep reached its 300-second limit; its
stub-pipeline test also failed because Proton accepted a zero container
digest. That same failure reproduces in the earlier binary. The local full
sweep is not counted as a pass.

The normal-execution 680-world-frame run then completed without a stack-size
override, crash or device loss. Its room snapshot contained 3,429 active
instances and 306 normal roots. Walking 8,328 top-level and 488,803 bottom-level
nodes found no missing nodes, invalid bounds, invalid vertex coordinates or
zero child links. The walk reached all referenced active children without
hitting its analysis limit. The ambient-light substitutes were disabled.
The room's character, walls, window and bunk were visible. This establishes
the tested room's structure integrity; it does not validate every later scene.

The subsequent clean benchmark attempt stopped after its 660-frame capture.
The tester later confirmed accidentally closing it. Device-loss and driver
timeout diagnostics were recorded during that interrupted attempt; it is
not evidence of an unexplained gameplay failure and supplies no FPS result.
The unchanged main result is retained, with no additional main run.


## Completed branch comparison

At the tester's request, the clean benchmark was repeated after the interrupted
attempt above, with the production runtime and all additional diagnostic
instrumentation disabled. No runtime code changed between those attempts.
The repeat completed 1,000 world frames without a stack-size override,
stack overflow, crash or device loss. A separate breadcrumb diagnostic also
completed 1,000 frames; it is not used for performance figures. Descriptor
validation was stopped at the tester's request before this clean rerun.
The interrupted attempt is excluded from the completed comparison.

Hardware: RTX 5090, NVIDIA 580.173.02, Core i9-14900KS, 64 GB RAM,
Pop!_OS 22.04, Proton 11.0. Series X, 3840×2160, Proton profile; both builds
used #155's production Proton launcher and native GPU-wait fixes, with no
#156 changes. Both disabled the diffuse/specular ambient-light substitutes.
Main `5d7cacf8` leaves the builder off; branch runtime `f9e2b41c` enables the
R-1 paths. The profile added afterward selects those same R-1 settings.

| Interval | Main FPS (ms/frame) | Branch FPS (ms/frame) |
|---|---:|---:|
| Opening, world frames 2–80 | 3.78 (264.45) | 2.82 (354.90) |
| First room, world frames 600–1000 | 5.22 (191.46) | 6.85 (146.09) |

Source: private unattended capture timestamps, completed frames divided by
elapsed time, one completed warm-cache run per build. Main's unchanged
existing result was reused; it was not run again. The opening camera differs
with timing, so its figure is not an identical-workload comparison. The room
cameras match. Neither measured room interval compiled pipelines, and no
build or GPU test ran concurrently with either benchmark.

The observed opening rate is 25.5% lower and the room rate is 31.1% higher.
The room gain includes fewer long stalls: medians of the periodic frame-time
summaries changed only from 150.15 to 145.60 ms. One successful pair does not
establish a repeatable 31% improvement, and these rates are not smooth gameplay.
The branch also does rendering work that main leaves out.

The opening character and room are visible. In the matching room captures,
the shadowed wall and bunk show more surface detail and the conspicuous blue
speckling near the lower bunk is reduced. This is an observed change without
the lighting substitutes, not a pixel-exact comparison with console output.
The profile remains opt-in; other cards, later scenes and long-session
stability are unmeasured. First-access address misses still occur while
streaming. R-1 remains open for that broader work.


## Packaged profile validation

The built executable's graphics report was checked on the same RTX 5090
with `proton` and `proton,ray-tracing`. All nine intended R-1/lighting settings
came from the new profile; other graphics settings were unchanged. It was
not selected by Proton alone. All 26 graphics resolver tests, both
Windows-target clippy configurations and repository policy passed.

The supplementary native Linux core sweep passed 61 tests and failed one
settings-file cleanup assertion: the non-Windows lock implementation leaves
its lock file behind. That source is identical to main; the supported native
Windows workspace suite passed at the tested runtime commit. This Linux
sweep is not counted as a full pass.
