# LEONIDA_DYNAMIC_SLOTS on a host view heap capped at 1,000,000 (NVIDIA)

Not measured here: no game run was made for this change. The figures below come from upstream
VIctory-NVIDIA's commit messages and from comments already in `crates/leonida-gpu/src/descriptor/host.rs`.

## What Leonida gave before

A host that caps shader-visible view heaps at 1,000,000 (NVIDIA) gets a null slot of 999,999 from
`probe_view_limit`. `dynamic_slots` returned 2^18 (262,144) whenever the null slot was below 1,000,000,
so on that host it always returned 2^18 and never read `LEONIDA_DYNAMIC_SLOTS`. The title asks for
1,245,184 views there (VIctory-NVIDIA a9632bc8), more than fit, so the heap was split into 737,855 title
slots kept in place and 262,144 dynamic ones. Hosts that take bigger heaps (AMD) were not affected.

Upstream VIctory-NVIDIA now gives 393,216 on that host:

- a6f6279b (Vladimir-Human): `VICTORY_DYNAMIC_SLOTS` is read on a capped host too, between 2^18 and
  524,288 (half the heap, leaving 475,711 title slots).
- d7c2d8a7 (trustno1-coder): 393,216 without the switch, leaving 606,783 title slots. With 262,144 up to
  1,900 draws were dropped in five seconds as a new area streamed in (see-through patches on the
  character, a ghosted picture); with 393,216 none on the same recorded walk. The commit names no card,
  CPU or driver.
- a9632bc8 (trustno1-coder), an earlier local version: with 2^18 and that fork's fast settings, 1,100 to
  4,800 of 12,000 to 16,600 tables a frame were refused, each a dropped draw; 524,288 brought it to 0 to
  33 a frame. No card named either, beyond NVIDIA.

## What changed

- `dynamic_slots` reads `LEONIDA_DYNAMIC_SLOTS` on a capped host as well, clamped to 262,144 to 524,288
  (the descriptor part of a6f6279b, renamed; its tests, the ambient change and the heap test helper are
  left out). Unset, it gives 2^18 as before, so nothing changes by default. Uncapped hosts and heaps
  with no null slot behave as before.
- Three other parts of a6f6279b's `dynamic_slots_for` are left out, so that nothing changes while the
  switch is unset:
  - Unset on a capped host, upstream gives the slots the title's count leaves spare (null slot minus
    count, even, up to 524,288), at least 2^18. Leonida gives 2^18. This title's count (1,245,184, per
    a9632bc8) leaves none spare, so here both give 2^18.
  - With no null slot, upstream takes the switch between 2^18 and four times that. Leonida keeps 2^18.
  - Upstream warns once when the switch asks for more than the cap. Leonida clamps without that warning;
    the capped-heap warning below gives the dynamic count it ended up with.
- The warning for a capped heap carries how many title (`fitted`) and dynamic (`dynamic`) slots it
  holds.
- A new opt-in profile, `nvidia-dynamic-slots` (vendor nvidia), sets `LEONIDA_DYNAMIC_SLOTS=393216`,
  d7c2d8a7's figure.

## Why it is not on by default

Each dynamic slot added on a capped host is one title slot fewer kept in place. A table that reaches
past them is made afresh in the dynamic slots, but the figures for how far the title reaches disagree:
the comment on `DYNAMIC` (from an earlier run of this fork) puts the highest slot seen at about 720,000,
past the 606,783 that 393,216 leaves, while d7c2d8a7 saw none past 475,711 on its walk. Which scenes
reach how far is not known (guess: it depends on the area). It also changes one vendor only, from one
walk on a card we cannot name, so per CLAUDE.md it is an opt-in profile until someone measures it.

## How to try it

On an NVIDIA card, run a pair with and without the profile in the same scene, for example
`-Profile nvidia-dynamic-slots` against no extra profile (add any profile you already use to both).
The diagnostics build's per-frame recording line gives dynamic slots "tables asked" and "refused";
compare refused tables, dropped draws and the shots, and report the card, driver and figures.
