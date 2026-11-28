# P-4: reuse physical-page CPU windows under Wine

DirectStorage decodes consecutive physical pages through `xmem::page_window`; other
physical-page writes go through `write_physical`. Both previously created and destroyed
a host section view on every request. These are CPU-side mappings, separate from the
page aliases the title maps for its own addresses.

With `LEONIDA_DSTORAGE_PERSISTENT_VIEW=1` on Wine, each allocation attempts one CPU view
of its whole section. Wine already creates these sections committed and sparse; mapping
them does not fill or touch every page. Windows production allocations retain their
existing behavior. A failed whole-section view falls back to the existing per-request
views. The `wine-page-windows` profile selects the switch; it is off by default.

A window holds its section alive through an `Arc`, including after its page numbers have
been freed. A per-section bitmap and condition variable serialize overlapping page ranges;
writers to disjoint pages can proceed together. Waiting releases the bitmap mutex and holds
neither the page catalog nor title-mapping lock. `write_physical` acquires and releases each
run separately, so it never retains a range while waiting for another one. DirectStorage's
existing publication after a write or partial decode failure is unchanged, as are title
aliases, `shown_at` byte ranges and GPU update notifications.

This advances P-4 by removing host mapping work from physical-page writes. It does not
batch `CopyPageMappingsBatchX` aliases or establish that the original streaming stalls
are solved; P-4 remains open.

## Validation method

Host: Core i9-14900KS, 64 GB RAM, Pop!_OS 22.04, Proton 11.0. The host has an RTX 5090
32 GB with NVIDIA 580.173.02; synthetic tests have GPU, display, audio and network disabled.
The benchmark has no resolution or game scene. Native Windows CI runs the same correctness
tests with explicit small persistent allocations, regardless of the production Wine gate.

The ignored `physical_page_window_benchmark` uses 64 synthetic 64 KiB pages, warms them,
then times 32,768 round-robin writes. The 1 KiB case begins 37 bytes into each page; the
64 KiB case fills the page. Allocation and final byte verification through independent
views are outside the timed region. Both binaries use the optimized `diag` profile,
Rust 1.98.1 and the same benchmark code, with main pinned to `369106b`. Runs alternate
baseline-first and candidate-first on CPU 2. This isolates view overhead; it does not time
disk reads, decompression, GPU uploads or frames.

The memory tests cover alias contents and exact published ranges, freeing page numbers
while retaining a window, forced whole-view failure, eight concurrent disjoint writers,
and an overlapping writer waiting while an independent page remains writable. Existing
tests cover range validation, cross-allocation writes and mapping behavior. The complete
memory suite passes with the production switch both on and off under Proton.

## CPU measurements

Six alternating pairs, no game or build running during measurement; milliseconds for the
whole 32,768-write loop, including page lookup, window creation/drop and filling the bytes:

| Write size | Main median (range) | Persistent median (range) | Median speedup |
|---|---:|---:|---:|
| 1 KiB | 326.819 (325.634-343.148) | 3.880 (3.835-3.950) | 84.2x |
| 64 KiB | 607.776 (605.043-626.071) | 43.673 (43.620-43.768) | 13.9x |

A candidate run with the switch off took 330.340 and 607.659 ms respectively, consistent
with retaining the original path. Every run verified the final bytes through independent
views. These are warm synthetic CPU measurements on one host, not a throughput guarantee
for cold streaming or an FPS gain.

Local Proton validation passed all 20 memory tests and all 16 DirectStorage tests with the
switch on, then again with it off. Windows CI at `76144d2` passed 839 tests (20 ignored),
including all five new persistent-window regressions, both default and all-features Clippy,
and the asset policy. The ignored benchmark is intended for explicit performance runs.
