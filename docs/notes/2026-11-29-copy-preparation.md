# P-3: avoid redundant memory checks during copy preparation

Two independent, off-by-default switches reduce memory-query work during copy
preparation. The placeholder change halved reported copy preparation in the
measured room, but neither experiment improved FPS. P-3 remains open. The
mapped-query change is retained at the tester's request for its reduction in
queries; a benefit in other workloads has not been measured.

## Runtime placeholder reservations

`LEONIDA_KNOWN_PLACEHOLDERS=1` records successful placeholder reservations made
by the runtime. Only a block the OS has confirmed uncommitted can use this
record to become a known hole. Soft section views are checked first, so an
unmapped address that represents live section bytes is not mistaken for an
empty hole. Mapping and unmapping, kernel writes, ordinary allocation, and
release retain the existing guard invalidation rules. Partial release removes
the affected range; a zero-length release queries the current allocation,
including a split part that no refresh has seen yet. Ordinary reservations
are not assumed to be placeholders.

The existing hole cache relies on `MemoryRegionInformationEx`.
[Proton 11.0 does not implement that information class](https://github.com/ValveSoftware/wine/blob/proton_11.0/dlls/ntdll/unix/virtual.c#L6095-L6162),
and its older region query does not fill the region-type flags either.
Consequently the original path keeps asking about holes that cannot be filled
by an ordinary commit. This leaves thousands of queries per frame and keeps
copy refreshes waiting behind the guards. Runtime reservation records supply
the missing proof without guessing from the protection flags.

## Mapped write-watch queries

`LEONIDA_WATCH_MAPPED=1` avoids `GetWriteWatch` when a range contains a section
view in the runtime's current mapping records. Section views cannot have the
private allocation's `MEM_WRITE_WATCH` bits. The previous path asked the OS
anyway when a view was not already known clean or protected, including after
writes and remaps. The new path returns the same unavailable answer and leaves
the ordinary guard/full-copy fallback in charge. It neither marks pages clean
nor removes copies. Diagnostics count bypassed ranges separately.

Mapping records are consulted each time; failed addresses are not cached. A
concurrent remap can select a conservative full copy, not reuse an old clean
answer. Unregistered memory still uses the OS query, and mixed ranges retain
the existing subdivision/fallback behavior. This is platform-independent
memory-tracking code, although gameplay measurement here uses Proton.

Neither switch is enabled by a shipped profile. No shader behavior changes.
Both switches can be enabled together; their combination passed the authored
regressions, but was not measured in gameplay.

## Three single runs

Hardware: RTX 5090, NVIDIA 580.173.02, i9-14900KS, 64 GB RAM, Pop!_OS 22.04,
Proton 11.0, Series X at 3840x2160. Current main was fetched before the work and
again before finalization; it remained `5d7cacf8`.

The tester requested one base and one candidate run, then explicitly allowed
one additional candidate run. The final change retains both experiments:

| Build | Revision | Additional switch |
|---|---|---|
| Main | `5d7cacf8` | None |
| Mapped queries | `a80ee886` | `LEONIDA_WATCH_MAPPED=1` |
| Placeholders | `35f2f60c` | `LEONIDA_KNOWN_PLACEHOLDERS=1` |

These are isolated measurements of each optimization, not a measurement of
both together. Each unattended run used the normal `proton` preset, copies of
the same starting save and warmed caches, and the same corrected native runtime
from PR #155 (vkd3d-proton `71cae091`, dxil-spirv `b540c8a2`). All used the same
Linux launcher with its dedicated driver cache. There was no shader change or
cache invalidation. No local builds, tests or other game runs overlapped them.

Each run reached 1,000 world frames in roughly five minutes. Enter was sent
during startup only; no gameplay movement was sent. FPS below is completed
frames divided by elapsed time between the two capture endpoints.

| Window | Main FPS | Mapped FPS | Placeholder FPS | Main ms/frame | Mapped ms/frame | Placeholder ms/frame |
|---|---:|---:|---:|---:|---:|---:|
| Opening, world +2 to +80 | 4.33 | 4.01 | 4.25 | 230.86 | 249.10 | 235.20 |
| First room, world +600 to +1000 | 7.33 | 7.30 | 7.05 | 136.44 | 137.03 | 141.81 |

The room's 400 frames took 54.574, 54.813 and 56.726 seconds respectively.
Median reported FPS was 7.35, 7.35 and 7.30, with median reported frame times
136.25, 135.95 and 136.85 ms across ten samples each. No room window had
pipelines being compiled. The room captures show the same stationary lit-room
composition, with some idle-animation differences. The opening is a moving
cutscene: equal frame offsets did not give identical camera timing. Single
runs cannot establish repeatable performance differences. In particular, the
placeholder run's elapsed room FPS was about 3.8% lower than main; this is not
an FPS improvement or evidence that enabling both will improve FPS.

## Work reduced, frame rate unchanged

Medians from diagnostics in the same room windows on the RTX 5090 above:

| Counter | Main | Mapped queries | Placeholders |
|---|---:|---:|---:|
| Frame line: copies, ms | 20.15 | 22.55 | 10.05 |
| Frame line: CPU preparing, ms | 54.95 | 50.35 | 38.50 |
| Submission-thread refresh, ms | 15.55 | 16.10 | 7.90 |
| Hole queries/frame | 17,408.5 | 18,401.5 | 2.0 |
| Refused write-watch queries/frame | 219 | 5 | 228 |
| Bypassed mapped queries/frame | 0 | 216 | 0 |
| Kernel-query time across threads, ms | 4.60 | 2.80 | 5.00 |
| Guard wait across threads, ms | 25.30 | 27.90 | 14.10 |
| Frame line: GPU wait, ms | 72.10 | 73.55 | 86.50 |

Frame-line medians have ten samples per run; the other counters have 50, 50
and 51 samples respectively. Timings across threads overlap and must not be
added to get frame time. The frame line's `copies` time includes dirty-page
queries and synchronization; it is not memory bandwidth alone.

The placeholder run reduced reported room copy preparation by about 50% and
CPU preparation by about 30%. GPU wait increased and the frame did not get
shorter. In the opening, reported copy preparation was 94.8, 114.0 and 40.6 ms,
and CPU preparation was 226.1, 225.2 and 117.1 ms, but each has only three
samples and the camera timing differs. These figures identify reduced work,
not a demonstrated smoothness improvement or a result for other hardware.

All three runs completed without a stack overflow, crash report or device
loss. Private captures showed a visible intro and the same lit room; no new
missing surface or lighting regression was observed. This is not a claim of
full rendering correctness or long-session stability. No graphics improvement
was established by these changes.

## Validation

- All eleven authored regressions passed under Proton with both switches on:
  interval boundaries and holes, a byte oracle for reservation reuse, kernel
  writers, actual section mapping/unmapping and alias writes, unseen split
  release, replacement by private memory, soft views, and preserving dirty
  bits when an address stops being recorded as a view.
- The final combined watch suite passed 46 tests and failed only
  `what_is_left_alone_is_no_known_hole`. Unmodified main passed 37 and failed
  that same test in the same Proton environment. It was not weakened or
  skipped. The two additional interval tests passed separately.
- Strict Windows-target workspace Clippy passed with default and all features;
  the final diagnostics executable and GPU test binaries built successfully.
- `cargo xtask policy` and `git diff --check` passed.
- Native Windows full-workspace tests and both strict Clippy configurations
  passed for the [mapped-query candidate](https://github.com/ProjectLeonidaL/leonida/actions/runs/46320227049)
  and [placeholder candidate](https://github.com/ProjectLeonidaL/leonida/actions/runs/46321977113).
  Final combined-revision CI is reported on PR #156.

Investigation, implementation and validation are AI-assisted. Only figures
and authored prose are published; game data and derived artifacts stay private
and outside the repository.
