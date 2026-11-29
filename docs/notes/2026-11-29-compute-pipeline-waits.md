# R-13: a dispatch can wait for its compute pipeline instead of being dropped

Ported from trustno1-coder/VIctory-NVIDIA 8d5f456f (PR #243, itself from fxceless/victory-fork
a42b627) and its test 923e38cc, then changed here. Ships off by default.

## What changed

When a draw or dispatch needs a pipeline that is still being made, it waits within the frame's
budget and is dropped if the pipeline is not there in time. A dropped draw comes back next
frame. A dropped dispatch may not: the title runs some compute passes once, at a scene cut, and
what they leave is read for the whole scene. Upstream saw the room before stay blended over the
picture for minutes.

With `LEONIDA_PIPELINE_COMPUTE_WAIT=1`, a pipeline whose stages are all compute and that keeps
no graphics state waits longer than a draw:

- it waits for the pipeline workers from its own budget of 10 s per title frame over all
  threads, beside the budgets for draws and passes over the screen;
- each compute pipeline gets at most 10 s of waiting over all frames, after which its
  dispatches are dropped as before, so one that never finishes can't stall every frame;
- it ignores `LEONIDA_PIPELINE_WAIT_CAP_MS` (#136), since a dropped one-time dispatch costs a
  whole scene.

Only `1` turns it on; it is read once. With it off nothing changes.

This departs from upstream, which builds the pipeline on the asking thread with no limit and has
it on by default. Built that way here (the first version of this branch), the title stopped on
its 30 s GPU watchdog in its first run, about 90 s in while loading, with a warm pipeline
library: one frame bound about 600 compute pipelines for the first time and made them one after
another on a recording thread. The upstream test that asserted the inline build is replaced by
two: one for the compute budget, one checking that a pipeline past its 10 s is neither made nor
waited for.

## Why it is off by default

With the 10 s ceiling it was stable in every run, but it trades dropped draws and dispatches for
freezes of up to 10 s, which is the stutter this fork wants gone. Warm, it gained nothing; on a
cold pipeline library it cut the frame time but froze about a dozen times per run. No run
showed the stale overlay it targets, with or without it, so the gain is not shown on this card.

## Measured

RTX 3080 12 GB, driver 621.24, Ryzen 7 7800X3D, 32 GB, Windows 11, Series X profile.
Unattended runs with `scripts\measure-run.ps1`, profiles `nvidia-swap` plus a local profile that
leaves out two passes. Before is main (30ab54a0), after is this item with the switch on in an
opt-in local profile. Cold runs moved the pipeline library aside first.

| Run | Before (main) | After (switch on) |
|---|---|---|
| Cutscene, warm library | 71.6, 86.5, 91.8 ms (three runs) | 78.1 ms (12.8 fps) |
| Play, warm library | 53.4 ms (same scene, main's pipeline code) | 52.9 ms (18.9 fps) |
| Cutscene, cold library | 67.1 and 67.2 ms (14.9 fps) | 60.4 and 57.7 ms (16.6 and 17.4 fps) |

- Warm cutscene and warm play: within noise. The longest play frame went from 0.66 s to 4.7 s,
  and loading frames waited up to 14.6 s for pipelines (longest frame 11.6 s).
- Cold cutscene: 7 to 9 ms a frame shorter in both pairs, with about half the dropped draws and
  dispatches (12.4k to 13.8k against 23.7k to 24.7k from 100 s on) and about a third of the
  frames over 100 ms. But each run had 11 or 12 freezes of about 10 s (longest frame 10 to
  11 s against 0.67 to 0.85 s), and the world arrived 12 to 13 s later (79 to 80 s against 67).
- Pipeline waits summed over threads reached 15.5 s in one frame, against the 30 s watchdog.
- No device loss or crash report in any of the six runs with the ceiling. The inline build
  crashed on the watchdog in its one run.
- Picture: main's cold cutscene runs had large near-black areas at frames 300 and 600 (up to 44%
  of a letterboxed frame), the switch's cold runs had none. That may be the switch filling
  surfaces that would be missing, but the scenes are not aligned frame for frame, so it is a
  guess. One warm switch cutscene run had an almost white frame at 600 that none of six main
  runs had; with one run, probably timing. These come from brightness and tile figures, not from
  someone looking at every shot.

## Not measured

Other NVIDIA cards, AMD and Intel. A slower CPU with fewer pipeline workers has less margin to
the watchdog. No run reached a scene known to show the stale overlay.

## Left to do

If someone takes it further: a lower per-frame ceiling (2 to 3 s) would cut the freezes but lose
one-off passes slower than that, or wait only for dispatches the title runs once. After a clean
cold pair showing the overlay fixed without freezes, it could be proposed for `base`, since
waiting is what the console does.
