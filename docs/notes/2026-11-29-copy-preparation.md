# P-3: copy preparation

Investigation in progress against `main` at `5d7cacf8`. The target is the CPU work
that prepares title-memory copies for submission, including dirty-page queries
and synchronization. The frame line's `copies` time includes this work; it is
not a measurement of memory bandwidth alone.

Validation will use authored regression tests and one unattended game run each
of the base and candidate, with the same starting save, warmed caches, runtime,
graphics settings and hardware. Figures and picture observations will be added
here before review. No performance improvement is claimed yet.

Investigation, implementation and validation are AI-assisted.
