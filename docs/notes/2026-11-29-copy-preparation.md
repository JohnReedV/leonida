# P-3: retain known placeholder holes during copy preparation

# New candidate: runtime placeholder reservations

`LEONIDA_KNOWN_PLACEHOLDERS=1` records successful placeholder reservations made
by the runtime. Only a block the OS has confirmed uncommitted can use this
record to become a known hole. Mapping and unmapping, kernel writes, ordinary
allocation, and release retain the existing guard invalidation rules. Partial
release removes the affected range; a zero-length release queries the current
allocation, including a split part that no refresh has seen yet. Ordinary
reservations are not assumed to be placeholders. The switch is off by default.

The existing hole cache relies on `MemoryRegionInformationEx`.
[Proton 11.0 does not implement that information class](https://github.com/ValveSoftware/wine/blob/proton_11.0/dlls/ntdll/unix/virtual.c#L6095-L6162),
and its older region query does not fill the region-type flags either.
Consequently the original path keeps asking about holes that cannot be filled
by an ordinary commit. This leaves thousands of queries per frame and keeps
copy refreshes waiting behind the guards. Runtime reservation records supply
the missing proof without guessing from the protection flags.

Six authored regressions cover range invalidation against a byte oracle,
known-hole reuse, kernel writers and remapping, actual section mapping and
unmapping, split release before any refresh, and replacement by private memory.
All passed under Proton. Gameplay validation of this candidate is pending.
The first experiment below has been removed from the implementation.

## First experiment: mapped write-watch queries

Based on `main` at `5d7cacf8`. The frame line's `copies` time includes dirty-page
queries and synchronization; it is not memory bandwidth alone. Existing private
intro measurements on an RTX 5090, NVIDIA 580.173.02, i9-14900KS, 64 GB RAM,
Pop!_OS 22.04 and Proton 11.0, Series X at 3840x2160, showed a 250.4 ms frame
window with 107.2 ms spent refreshing copies on the submission thread. Across
threads, write-watch queries took 92.9 ms and 243 queries were refused. These
overlapping thread timings must not be added to get a frame time.

`LEONIDA_WATCH_MAPPED=1` avoids `GetWriteWatch` when a range contains a section
view in the runtime's current mapping records. Section views cannot have the
private allocation's `MEM_WRITE_WATCH` bits. The previous path asked the OS
anyway when a view was not already known clean or protected, including after
writes and remaps. The new path returns the same unavailable answer and leaves
the ordinary guard/full-copy fallback in charge. It neither marks pages clean
nor removes copies. The diagnostic line counts bypassed ranges separately.

Mapping records are consulted each time; failed addresses are not cached. A
concurrent remap can select a conservative full copy, not reuse an old clean
answer. Unregistered memory still uses the OS query, and mixed ranges retain
the existing subdivision/fallback behavior. This is platform-independent
memory-tracking code, although gameplay measurement here uses Proton.

The switch is off by default. Authored tests cover boundaries, holes and mixed
ranges against a linear oracle, alias writes through actual section views, and
removal of a mapping record without losing the OS's outstanding dirty bits.

## One base run and one candidate run

**No meaningful FPS improvement was measured for this first experiment.**
Its implementation was removed. P-3 remains open.

The hardware, driver, platform and output were as above. Unattended runs used
base `5d7cacf8` and candidate `a80ee886`, the normal `proton` preset, copies of
the same starting save and warmed caches, and the same corrected native runtime
from PR #155 (vkd3d-proton `71cae091`, dxil-spirv `b540c8a2`). Both used the
same Linux launcher with its dedicated driver cache. The candidate additionally
set `LEONIDA_WATCH_MAPPED=1`. There was no shader change or cache invalidation.
No builds, local tests or other game runs overlapped either measurement.

Each run lasted about 4 minutes 40 seconds and reached 1,000 world frames.
Enter was sent during startup only; no gameplay movement was sent. FPS below
is completed frames divided by elapsed time between the two capture endpoints.

| Window | Base FPS | Candidate FPS | Base ms/frame | Candidate ms/frame |
|---|---:|---:|---:|---:|
| Opening, world +2 to +80 | 4.33 | 4.01 | 230.86 | 249.10 |
| First room, world +600 to +1000 | 7.33 | 7.30 | 136.44 | 137.03 |

The room's 400 frames took 54.574 and 54.813 seconds. Median reported FPS was
7.35 in both, with median reported frame times 136.25 and 135.95 ms across ten
samples each. Neither room window had pipelines being compiled. The opening
is a moving cutscene: equal frame offsets do not guarantee identical camera
timing. This single pair, requested by the tester, cannot establish repeatable
performance differences.

In the opening window, median kernel-query time across threads fell from
76.35 to 42.30 ms/frame and refused queries from 266.5 to 7, with 257 mapped
ranges bypassed per frame. But the submitting thread's median refresh time
rose from 64.7 to 80.4 ms; total preparation and FPS did not improve. These
diagnostic counters are overlapping thread work, not additive frame costs.
Avoiding rejected queries alone did not remove the bottleneck.

Both runs completed without a stack overflow, crash report or device loss.
Private captures showed a visible intro and the same lit room composition;
no new missing surface or lighting regression was observed. This is not a
claim of full rendering correctness or long-session stability.

## Checks for the first experiment

- All four authored regressions passed under Proton: two interval tests and
  two tests using actual Windows memory allocations and section views.
- The local watch suite with the switch off and on passed 39 tests and failed
  `what_is_left_alone_is_no_known_hole`. Unmodified main passed 37 and failed
  that same test under the same Proton environment. It was not weakened or
  skipped. Native Windows workspace tests passed.
- Strict Windows-target workspace Clippy passed with default and all features.
- `cargo xtask policy` and `git diff --check` passed.
- [Windows CI for the measured implementation](https://github.com/ProjectLeonidaL/leonida/actions/runs/46320227049)
  passed the full workspace tests and both strict Clippy configurations.

Investigation, implementation and validation are AI-assisted.
