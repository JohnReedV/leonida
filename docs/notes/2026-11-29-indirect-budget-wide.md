# R-15: an optional 2^30 indirect budget a list (`LEONIDA_INDIRECT_BUDGET_WIDE`)

Hand port of PastiiJay/klbf-lab 0873f226, which rewrote trustno1-coder/VIctory-NVIDIA 96fc904
by exotiquee. Not a cherry-pick: the code around the clamps differs here.

## What it does

The indirect clamps give each host list a budget of 2^27 vertex instances or threads. Records
past it run empty, so a list of garbage records cannot hang the card. klbf-lab found that the
title draws its vegetation with thousands of instanced indirect records a list, that 2^27 ran
valid records empty in normal play, and that which ones changed from frame to frame as the
clamp's groups raced for the budget. Clumps of trees and plants blinked in and out.

With `LEONIDA_INDIRECT_BUDGET_WIDE=1` the budget is 2^30. Both clamp shaders (`indirect.rs`
and `indirect/batch.rs`) now read the budget from a `BUDGET_SHIFT` define, 27 when nothing
defines it, and `make_from` adds `#define BUDGET_SHIFT 30` only when the switch is on. With it
off the clamps compile from the same text as before. The frame line in `host.rs` prints the
budget in use.

2^30 is still a hang guard by klbf-lab's account: a list that spends all of it on garbage is a
few tenths of a second of card time, under the 2 s after which Windows removes the device. That
figure was not measured here.

## Off by default

The switch is read once and only the exact value `1` turns it on. No profile in
`gpu-profiles.json` sets it. It stays off because no gain was seen on the one card it was
tested on: there the 2^27 budget was never reached, so the switch had nothing to do.

## Measured

RTX 3080 12 GB, driver 621.24, Ryzen 7 7800X3D, 32 GB, Windows 11. Unattended runs with
`scripts\measure-run.ps1`, 600 s each, figures from 360 s on. Before is `main`, with
`-Profile nvidia-swap` plus a local profile that leaves out two passes. After is the same plus
an opt-in local profile with the switch on. The resolution was not recorded with these runs.

| Save | Before (`main`) | After (this item) |
|------|-----------------|-------------------|
| Near the water | 18.8 fps, 53.1 ms a frame | 18.4 fps, 54.2 ms |
| Mid-story | 8.9 fps, 112.4 ms | 11.8 fps, 84.8 ms; repeat 10.8 fps, 92.7 ms |

- Near the water, the scene was the same in both runs up to frame 2000, and the figures are
  within the roughly 5 ms a run varies.
- Mid-story, the item runs are faster, but they showed a different scene from `main` from
  frame 600 on (a cutscene was held in both item runs and not on `main`). That is a scene
  difference, not a gain: the switch cannot change the work done when no record reaches the
  old budget.
- Records that ran empty for want of their list's budget: 0 in every frame line, on `main` at
  2^27 and with the switch at 2^30, on all three saves tried on `main` and the two tried with
  the item. No single record cost even 2^22.
- No device loss and no crash report in any run.
- The tile scan of the shots flagged no foliage problem and no flat-black tiles. One shot of
  the first mid-story item run, at frame 3000, was almost all white while the game drew a full
  scene; it did not come back in the repeat, and it cannot come from the switch, since no
  record was cut. It may be a bright moment in the game or an unrelated glitch.

So the flickering trees klbf-lab fixed were not seen on this card, with or without the switch.

## Not measured

- Other NVIDIA cards, AMD and Intel.
- Scenes where a list does pass 2^27: klbf-lab's figures say they exist, but none were found
  here, so whether the switch fixes flickering foliage is their account, not ours.
- How long a list of 2^30 garbage work takes on a card.

If you see trees or plants blinking, try the switch in an opt-in profile in
`gpu-profiles.local.json` and report your card, driver, scene and the frame line's count of
records that ran empty, with and without it.
