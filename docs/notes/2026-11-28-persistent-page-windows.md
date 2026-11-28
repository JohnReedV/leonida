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

Six alternating pairs, with our game test and compiler stopped during measurement; milliseconds for the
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

## Bounded game checks and limits

One six-minute run of main and one of the candidate, offline, using the same local assets
and copies of the same saved prefix/cache state: Series X, RTX 5090, NVIDIA 580.173.02,
Proton 11.0 and the same existing custom vkd3d-proton compatibility build. The private Linux
harness uses a hidden 3840 x 2160 test display, a silent audio sink and diagnostics captures;
Vulkan validation was off in both runs. This was not `scripts/measure-run.ps1` on Windows.
The baseline controller was stopped at 360 seconds; the candidate reached its 360-second
limit. Neither exit is a game crash. Neither run reached a completed 3D-world capture.

| Observation | Main | Candidate |
|---|---:|---:|
| Mapping failures | 0 | 0 |
| Device-removed errors | 0 | 0 |
| New or modified crash reports | 0 | 0 |
| Captured frames | 62 | 67 |
| Maximum sampled draws per frame | 22 | 28 |
| Whole-section CPU views reported available | Not enabled | 3 |

The captures show loading artwork and fades in both builds. They do not validate 3D
rendering or establish a frame-rate gain. Differences in capture/draw counts are not
performance evidence; there was only one bounded pair and no matched gameplay scene.
The option stays off by default pending sustained streaming/gameplay and other-host tests.
All test processes and silent audio sinks were removed; host display power state was unchanged.
