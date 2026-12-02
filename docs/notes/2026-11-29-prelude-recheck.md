# R-14: a prelude upload checks again at submission that the host has not written the texture

Ported from trustno1-coder/VIctory-NVIDIA 3f6ba011 (PR #33).

## What changed and why

With `LEONIDA_PRELUDE_UPLOADS=1` a texture's upload is recorded in a prelude that runs just before
the list that samples it. With `LEONIDA_THIN=1` lists are recorded on several threads, so a list
that samples a texture can be recorded just before the list whose copy or resolve writes it, and be
submitted after it. Its prelude then copies title memory, which the console's GPU copy filled and
ours never does, over what the host copy wrote, and nothing uploads a host-written texture again.
The source saw a face drawn as coloured specks, or blue with lines, for a whole scene, in about half
its runs (RTX 5080 there).

With the switch on, `PreludeUpload::finish_refresh` in `crates/leonida-gpu/src/texture.rs` checks
again at submission whether the host has written the texture, and leaves the upload out if it has.
The first 8 times, and then at every power of two, it logs a warning with the texture's size and
format.

This is a `shortcut:`. Host writes are marked when the copy is recorded, not when its list is
submitted, so a list submitted before the copy's list loses its upload too, and its draws sample the
host copy as it was (never filled on a first upload), where the console samples the texture as it
was before the copy. Marking host writes at the copy list's submission would tell the two apart.
Upstream 3f6ba011 has the same limit.

## Switch

`LEONIDA_PRELUDE_RECHECK=1` turns it on; unset or any other value leaves it off, as before. Upstream
has it on unless switched off. Here it is off by default and no profile in `gpu-profiles.json` sets
it, `nvidia-swap` included: the runs below showed no gain and no fixed picture on the one card
measured. It only matters with both `LEONIDA_THIN=1` and `LEONIDA_PRELUDE_UPLOADS=1`.

## Measured

RTX 3080 12 GB, driver 621.24, Ryzen 7 7800X3D, 32 GB, Windows 11, Series X, unattended
`scripts\measure-run.ps1` runs of 600 s on two test saves (one on a boat, one in a house), with
`base`, `nvidia-swap` and a local profile that leaves out two passes. Before is `main`, after is
this item with `LEONIDA_PRELUDE_RECHECK=1` in an opt-in local profile.

| Save, base | Before | After |
|---|---|---|
| Boat, main 0996bc37 | 18.8 fps, 53.1 ms a frame | 17.0 fps, 58.8 ms a frame |
| House, main 0996bc37 | 17.0 fps, 58.7 ms a frame | 17.0 fps, 58.8 ms a frame |
| House, main 79c6106a | 13.0 fps, 76.9 ms a frame | 15.2 fps, 65.7 ms a frame |

- The pairs mostly landed in different views, because the cutscene skip sends a run down a different
  camera path. The item's boat run was in a heavier view (about 9,400 draws a frame against about
  3,900). One run each varies by about 5 ms a frame, so none of these differences is real.
- Stability: all 6 runs ran to the timeout, with no device loss and no crash report, on both sides.
- The recheck fired on this card: 8 and 9 warnings in two of the three item runs (block-compressed
  colour textures, 256x256 apart from one 2048x2048), none in the third.
- Picture: no coloured specks or long blue lines on main or on the item in any shot, so nothing for
  the recheck to clear. Counts of white specks and thin blue pixels were in the same range on both
  sides and followed the view, not the build. The one same-view pair (house, last shot, on
  79c6106a) was cleaner with the item, but the recheck left out nothing in that run, so it ran
  the same code as main and the difference is run-to-run spread.
- A near-white picture for about 80 s early in the house save shows on main 79c6106a and on the
  item alike, so it is not this change. It deserves its own look.

## Not measured

- Any other NVIDIA card, AMD or Intel.
- The RTX 5080 setup the source saw the bug on. Someone who sees specks or blue lines on a face
  with `nvidia-swap` can try `LEONIDA_PRELUDE_RECHECK=1` and report their card, driver and what
  they saw.
- Whether the recheck changes how dark the player looks: there was no reliable way to find the
  character in a shot.
