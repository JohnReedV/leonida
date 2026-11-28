# UP-5: an estimate of the indirect light where the title's rays find nothing (experimental, off by default)

Ported from [trustno1-coder/VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA), commits
1316d08 (the stand-in) and 826ba15 (violet garbage of the probes' memory dropped), applied with
`git cherry-pick` and `scripts/rename-from-upstream.ps1`. Upstream's `VICTORY_AMBIENT` and
`VICTORY_AMBIENT_SHADE` are `LEONIDA_AMBIENT` and `LEONIDA_AMBIENT_SHADE` here. That a stand-in can go
where it goes, the shade in creases and the constant are beloooo's (Belobug/VIctory-Belobug-AMD
06031237, 4f45ab88, cd9f78ce), as upstream credits them.

## What it changes

With the ray-tracing structure builder off (the default; `LEONIDA_BVH_BUILDER=1` asks for it) the
title's rays find nothing. Its program that resolves the diffuse light of its screen probes then
leaves the sky's light outdoors, nothing indoors (walls stay black where no lamp or sun reaches) and,
in blocks of tiles, whatever the probes' memory held. With `LEONIDA_AMBIENT=1`
(`crates/leonida-gpu/src/ambient.rs`):

- after the title's program that keeps the light visible surfaces send out (for its own screen
  traces, the frame before), that light is averaged in 64x36 cells, with a slow mean of the last
  seconds beside it;
- right after the resolve, the cells are gathered at 160x90 points as a directional value, each
  pixel takes it between the points around it by depth, with its normal and a shade in creases, and
  the resolve's output is raised to it. What the program left counts up to four times the estimate.

- `LEONIDA_AMBIENT=1` turns it on, with the full estimate. Anything else is off and leaves the
  title's own output.
- `LEONIDA_AMBIENT_SHARE=<n>`: that share of the estimate instead (unset: `1`).
- `LEONIDA_AMBIENT_CONSTANT=<n>`: the constant mode, the same light everywhere, as beloooo's fork
  has it. It wins over the share.

The share and the constant are read only when the switch is `1`. Upstream's `VICTORY_AMBIENT` took
the share or `constant:<level>` as its value; here the switch is `1` or off, as the other switches
are, so a stray `true` or `0.5` in a profile does not turn it on. No profile in `gpu-profiles.json`
sets any of them.

`LEONIDA_AMBIENT_SHADE=<strength>,<metres>` sets the creases (`1,0.6`). The stand-in is off while the
builder runs.

Which two programs of the title it follows is not in the code (upstream finds them by their names,
which are the title's): they are named at run time, the way sanchaton's branch of the same port
does it (sanchaton/leonida-legacy, R-11):

`LEONIDA_AMBIENT_PROGRAMS=resolve:<program>;radiance:<program>` (`,` also separates), where a
program is the 16-digit shader hash the log's "first bind" lines print, or a name its container
holds (8 characters or more). A role may be named more than once. An entry it cannot read is left
out with a warning; with `LEONIDA_AMBIENT` on and no program named it warns once and does nothing.

The images are taken from fixed places in their tables (upstream's). Since the programs are named by
hand, what is bound there is checked before anything is recorded: an unordered view of a 2D image in
the expected format, and for the depth a shader view that is not a stencil view, of the image's
size. Where the title binds only the stencil at the depth's place, the depth target of the image's
size that the program also reads is taken instead. Both are sanchaton's. When a table or an image is
not what is expected, it logs that once and records nothing.

## Not ported

Upstream's later work on the same module, each a pull request of its own under UP-5:
`VICTORY_AMBIENT_AIR` (6c105a5), `VICTORY_AMBIENT_ONCE` (8cf0a75) and `VICTORY_AMBIENT_MOST`
(77e13a9, taken out upstream in 6395727), as sanchaton's branch has them, and the stand-in for
reflections, `VICTORY_AMBIENT_SPECULAR` (2db59d4, 9f6fb77). There is no profile for it in
`gpu-profiles.json`: the stand-in does nothing without the programs named, and those stay in the
user's own file.

## Measured

`cargo test -p leonida-gpu ambient` on an RTX 3060 Ti 8 GB, driver 621.24: the five passes compile
with the system's compiler and the host takes their pipelines.

Measured on `192eec8` (branch based on `main` `40aaa84`), the diagnostics build, on a Ryzen 7
5800X with an RTX 3060 Ti 8 GB, driver 621.24, `series-x`. The display mode reported to the title
was the default 3840x2160 (no `LEONIDA_DISPLAY_MODE`); the title's own render size was not
recorded. Six `scripts/measure-run.ps1` runs, three pairs with off and on taking turns: 01 to 04 in
one series after a run that warmed the caches and is not counted, 05 and 06 in a second. The
player was moved by hand through the world at a different pace in each run, so the scene differs
between runs. Off is `-Profile nvidia-code-tables,nvidia-8gb`; on adds an opt-in `ambient` profile
with `LEONIDA_AMBIENT=1` and the programs, and the two differ in nothing else. Figures are
`summary.txt`'s, the medians of the frame lines from 420 s on, in ms:

| run | frame | median frame | on the GPU | preparing | copying back | draws |
|---|---|---|---|---|---|---|
| 01 off | 156.9 | 158 | 45.0 | 84.9 | 42.8 | 4204 |
| 02 on | 208.2 | 185 | 48.4 | 102.2 | 50.6 | 3196 |
| 03 off | 247.9 | 209 | 46.1 | 122.7 | 52.6 | 3126 |
| 04 on | 154.6 | 150 | 51.0 | 76.0 | 34.4 | 3399 |
| 05 off | 153.4 | 155 | 45.2 | 85.1 | 48.0 | 5598 |
| 06 on | 178.5 | 174 | 51.6 | 93.6 | 50.2 | 8173 |

- The stand-in ran in every on run (the log has its first lines for both programs and no line
  saying it did not run) and in no off run. No run lost the device, and measure-run's crash-report
  check found nothing.
- Its cost on the frame could not be told apart from the spread between runs: the frame is mostly
  preparing and copying back on this machine, and the pairs moved +51, -93 and +25 ms.
- The time on the GPU was higher with it in all three pairs: 3.4, 4.9 and 6.4 ms, or 8 to 14 % more
  of the card's time. Over the whole of each run (the log's frame lines, loading included) the
  differences are -0.2, +1.3 and +2.4 ms. That points to a real cost of a few milliseconds on this
  card, but with the scene differing between runs it is not a clean measurement.
- The draws differ between runs because the scene does (06 drew 46 % more than 05), not because of
  the stand-in, which adds compute passes only.

The shots taken 600 and 1000 frames after the world's first frame (05 and 06 also at 1500),
compared by eye; the two shots in a pair show similar places at similar times, not the same view:

- At frame 600, in the first two pairs, the scene is brighter with the stand-in where it was close
  to black without it. In the first pair the gain was mostly on the characters, and light through
  a window showed that was missing without it. In the second pair it covered the characters and
  their surroundings.
- Faces and characters, a partial gain. With it off, the player's character was drawn with black
  surfaces in 01 and 03, and in 05 every character's face was black for the whole run. With it on,
  the player's character was not black in 02 or 04. In 06 the player's face was black about half
  the time, coming and going, and some other characters' faces were black while others were right.
  What decides when a face stays black was not found.
- At frame 1000 the views match less well and the difference is smaller. With the stand-in the
  scene looks less hazy and less yellow rather than simply brighter, and in the first pair a little
  darker.
- Doors along a corridor that were textured in 03 were black in 04. In 05 and 06 the doors and the
  corridor were textured in both runs (much darker in 05, some too dark to tell whether they were
  drawn), so 04 most likely caught textures still arriving, not the stand-in.
- In 06, looking straight at a sunbeam through a window washed the picture out until the camera
  turned away, and the frame rate dropped while it lasted. In 05, moving the camera changed the
  light little.

Upstream's ray-tracing document puts the estimate at next to nothing a frame, against some 40 ms
more of the card's time a frame for the builder. The builder was not measured here.

## What it risks

- Wrong light where its assumption fails: what is off screen is taken to send out what is on
  screen. The slow mean keeps a turn into a dark corner from going black at once.
- A title build that moves the images in those tables leaves it doing nothing (logged once).
- It records on the title's list right after the program's dispatch and replaces the list's compute
  root signature and pipeline; the next dispatch binds the title's again.
- Until the follow-ups under "Not ported" land: a veil over rooms (without rays the probes hold
  the sky's light indoors, and nothing here bounds what the air scatters; `AIR`), rooms that go
  very bright towards a window (what the title's program left counts up to a fixed four times the
  estimate; `MOST`), and the stand-in's light feeding back into itself (the light it averages is
  the frame before's, which already holds its own; `ONCE`).
- Looking straight at a sunbeam through a window washed the picture out, with frame drops, until
  the camera turned away: seen in one run with it on (06) and not with it off. It matches the air's
  light (`AIR`) and the fixed bound (`MOST`) above; whether either fixes it is untested.

## How to try it

Put the switches in an opt-in profile in `gpu-profiles.local.json` (git ignores it), for example
`ambient` with `LEONIDA_AMBIENT=1` and `LEONIDA_AMBIENT_PROGRAMS`. The programs' hashes and names
come from your game: keep them in that file, never in a commit, an issue or a post. Compare
`scripts/measure-run.ps1` runs with and without it in the same series folder, twice each.
`-Profile` replaces the configured list, so name every profile in both runs. Look at rooms lit
only by lamps in the shots, and at the frame time in `summary.txt`.
