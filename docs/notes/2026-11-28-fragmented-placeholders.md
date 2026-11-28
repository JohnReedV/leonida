# R-8: contiguous mappings after fragmented placeholders

A synthetic reproduction on current main `47ed7c5` maps three physical pages separately, then
asks `XMemMapPhysicalPages` to map the same three pages as one consecutive run.
The second request returns null and leaves the destination reserved instead of
mapped. Each old view becomes its own placeholder when unmapped; splitting does
not combine those placeholders.

Windows requires a replacement view to match one placeholder exactly
([MapViewOfFile3](https://learn.microsoft.com/windows/win32/api/memoryapi/nf-memoryapi-mapviewoffile3)).
Combining placeholders requires their exact combined extent
([VirtualFree](https://learn.microsoft.com/windows/win32/api/memoryapi/nf-memoryapi-virtualfree)).
The recovery path splits any outside reserved fringes, joins the destination
placeholders, and retries the mapping once. The eager mapping path invokes recovery only after a multi-page host mapping fails.
The lazy mapping path invokes it only after the existing exact-placeholder check
fails. Successful mappings retain their existing host calls. Intersecting advisory
hole entries are invalidated before a split or join, including partial failures. The physical
mapping lock and reader protection remain held through recovery and publication;
source pages, neighboring mappings and reserved address space are preserved.

This fixes a reproducible prerequisite of R-8. It does not prove the cause of the
three historical grouped-alias rendering regressions. GPU alias mappings remain
page-by-page, and R-8 remains open. No vendor-specific profile or approximation is
introduced.

## Synthetic validation

Intel Core i9-14900KS, 64 GB RAM, Pop!_OS 22.04, Proton 11.0. These tests disable
GPU devices, display and audio sockets, and networking; no game files are mounted.
GPU, resolution and scene are not applicable to these CPU memory tests.

- The scatter-then-contiguous reproduction fails before the fix and passes after.
- A second reproduction cuts through reserved holes on both sides of an existing
  view. Exact-range joining alone fails; splitting the two boundary placeholders
  first makes it pass while preserving the outside mapped bytes and reserved holes.
- Both regressions fail on current main without the fix. Both pass with the fix
  for eager and lazy mappings; lazy views are touched before checking residency.
- All 24 xmem tests pass (one benchmark ignored), including physical alias contents, unknown-page prefix
  behavior, retained section lifetime and 2,000 remaps with a protected reader.

Windows CI on `041262b` and `76e4700` passed the full workspace tests and both default and
all-feature Clippy with warnings denied. Local Windows-target Clippy also passed
both configurations (BLAKE3 intrinsics selected for cross-compilation), and asset
policy passed. Native Linux workspace tests do not compile on either unchanged
main or this branch because Windows-only modules are not fully gated.

## Title-check limit

A private-display baseline run on the RTX 5090 32 GB (driver 580.173.02), the CPU
and memory above, Proton 11.0 and a 3840 x 2160 display, timed out at 360 seconds
in loading, before the opening 3D scene. Its sampled windows never reached the
500-draw world-frame threshold and reported no host physical-page mapping failure.
This is not a frame-rate or visual-improvement measurement. The test used copied
saves and caches, disabled networking, and a dedicated silent audio sink. Host
focus and display-power settings were identical before and after.

The six-minute loading observation does not link this synthetic bug to the earlier
R-8 artifacts. Matched world-600/world-1000 gameplay captures and frame-time
measurements are still required before enabling grouped alias mapping or claiming
an in-game improvement. The PR records the accompanying candidate smoke check.
