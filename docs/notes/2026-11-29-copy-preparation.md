# P-3: copy preparation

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

Validation will use authored regression tests and one unattended game run each
of the base and candidate, with the same starting save, warmed caches, runtime,
graphics settings and hardware. Figures and picture observations will be added
here before review. No performance improvement is claimed yet.

Investigation, implementation and validation are AI-assisted.
