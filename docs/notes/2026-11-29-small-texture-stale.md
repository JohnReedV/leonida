# R-12: small textures packed back to back no longer make one another stale

Ported from trustno1-coder/VIctory-NVIDIA 71add4c9 (PR #1264, by CristianCiubancan), fitted to
`crates/leonida-gpu/src/descriptor/host.rs`.

## What changed and why

Under the default rule (`Rule::Start`) a new view made every older view stale whose range met the
new view's first 4 KiB. Small textures and tables, often 256 bytes, sit back to back in one 4 KiB
block, so each new one nulled its neighbours and they were re-made over and over. That is the same
failure as a black or missing surface when a nulled view is read before it comes back.

Now two views clash only where one starts inside the other's head: its first 4 KiB, or all of it
when the texture is shorter than that. A view starting at the same address or inside another's
bytes still makes that one stale. Views at address 0 no longer enter the spans under any rule, so
they never make another view stale; a slot rewritten with address 0 is still dropped from its old
place. The `Overlap` and `Never` rules are otherwise unchanged.

The upstream tests are ported with our own addresses and slot numbers in place of values from a
run log: `small_neighbours_stay` and `views_of_no_memory_take_no_place`.

## Switch

None. It fixes our own stale-view bookkeeping, so it is on for everyone. If a run ever shows a late
or wrong texture that this causes, the plan is to gate it behind `LEONIDA_STALE_EXACT=1`; no run so
far needed that.

## Measured

RTX 3080 12 GB, driver 621.24, Ryzen 7 7800X3D, 32 GB, Windows 11. Unattended runs with
`scripts\measure-run.ps1`, profiles `nvidia-swap` plus a local profile that leaves out two passes,
600 s from 360 s with cutscenes skipped unless said otherwise. The game resolution was the owner's
own setting and is not recorded here. Before is `main`, after is this item.

| Scene | Before (main), ms a frame | After, ms a frame |
|---|---|---|
| Saved game in the city, same spot | 92.7 (10.8 fps) | 84.5 (11.8 fps) |
| Saved game in the city, all runs | 84.8, 92.7, 112.4 | 76.1, 84.5 |
| Saved game on a boat, same spot | 53.1 (median 48) | 53.5 (median 49) |
| Cutscene from a live save, 480 s | 67.0, 68.3, 79.3, 67.2 | 64.4 |
| Automatic profile only, live save | 232.5 | 241.5 |

The city save's "before" runs are main's code; two of them also had a switch that never acted. One
run each varies by about 5 ms a frame, so the frame time is the same within the spread: no gain, no
loss. The automatic run used a different window (420 s from 170 s on main).

The figure this item is about moved a lot: views made stale by a newer view of other memory, per
run. On main it was 142,120 to 335,297 a run; with the item it was 2 to 65. Views made due by memory
writes and views found unmapped stayed the same order of magnitude.

No run lost the device or wrote a crash report (6 runs with the item).

The picture: no black areas were flagged in the matched play shots with or without the item, so
these runs neither show the black distant buildings nor their absence. The cutscene shots were
brighter with the item at most frames (mean luma 95 against 75 at one frame, 57 against 47 at
another). That fits surfaces no longer coming out dark, but it could be timing drift; it is a guess
until someone compares the pictures by eye.

## Not measured

Other NVIDIA cards, AMD and Intel. Black interiors and black boat water were not on screen in these
runs, so whether the item helps them is untested.
