# Cards measured: RTX 4060 Ti 16 GB

One tester's report (sybau) from the launcher's PC check, as they gave it: a baseline run, no
setting changed. Nothing here quotes game data.

RTX 4060 Ti 16 GB (16,107 MB), Core Ultra 7 265K, 31 GB RAM, driver 621.40, Windows 11 Pro 26H2
build 26300, screen 3840x2160 at 60 Hz (the render size is not in the report). The report counts
two adapters; which one ran the game is not in it beyond the card named above. Release build
635, version 0.1.0, commit `f2ca270` on `main` (2026-11-28), so it has the constant buffer view
fix ([S-6 note](2026-11-27-cbv-64k-limit.md)). Launcher 0.3.1, `base` applied, shader warm-up
done before testing, frame log on. Boat mission.

| Span | fps | Median frame | 99 % under | Longest frame | Over 50 ms | Over 100 ms |
|---|---|---|---|---|---|---|
| last 122 s of a longer run | 6.9 | 156 ms | 643 ms | 1,018 ms | 516 | 465 |

- The game closed normally, no crash report. The form says no black or missing parts, but the
  tester describes a black sun and a sea that looks solid or mostly white. The RTX 4060 Ti 8 GB
  showed the same flat white water at the boat
  ([its note](2026-11-27-rtx4060ti-8gb-switch-tests.md)), so it is not a lack of video memory.
- The 8 GB model of the same card had a 148 ms median at the boat with `base` after the warm-up,
  hand-played, on another build and at a screen size not given. Here the card has twice the
  memory and drew at 4K and got 156 ms. A guess: at the boat neither memory nor resolution is
  what holds the frame back.
- The tester says the game ran better on a different build; which build and what was better
  were not given.
- The last line of the script's block came through cut off, so the draw count and the end of
  the run's figures are missing.
- One report, `base` only. The section below has the tester's readings with profiles, by eye.

## With `nvidia-swap` and DLSS frame generation, by eye

A later message from the same tester, in their words. No report came with it, so these are
readings from the screen, not the script's figures. In it they give the CPU as a Core Ultra 7
267K; the script's block said 265K, which is kept above.

- A build they made themselves (build and commit not given), with the opt-in profiles
  `nvidia-swap`, `nvidia-code-tables`, `dlss` and `dlss-framegen`: about 3 to 12 fps in the
  first cutscene, 12 to 15 fps in the second and 10 to 12 fps in play. Artifacts on the boat
  and on the rear door of a truck.
- The launcher before its update 729 stayed at 3 to 4 fps. After it, 12 to 16 fps in
  cutscenes and the artifacts were gone, but characters and scenes loaded their detail late.
- A screenshot of the launcher's settings, probably theirs (a guess: it came without a name),
  described and not added. DLSS upscaling at performance with preset 13, DLSS frame generation
  on, the four profiles above in `LEONIDA_PROFILE`, and `LEONIDA_LEVELS_ON_DEMAND=1`,
  `LEONIDA_AMBIENT=1`, `LEONIDA_AMBIENT_SPECULAR=1` and `LEONIDA_EARLY_DEPTH=1` set on their
  own. `nvidia-swap` sets levels on demand to 0; an explicit value beats a profile, so this
  run had it on. A guess: that is where the late detail comes from, since levels on demand
  loads texture levels when they are first drawn.
- Whether the fps they read counts the generated frames is not known. With 2x frame
  generation the frames drawn would be about half of what is shown.
- This is the first word of DLSS frame generation on an RTX 40 card; the `dlss-framegen`
  profile has it as not run yet. Readings by eye, so no profile changes.

## A launcher baseline on build 744

The same tester, 2026-11-29: release build 744, commit `30ab54a` on `main`, launcher 0.4.0,
driver 621.40,
Core Ultra 7 265K (the script's reading again), 3840x2160 at 60 Hz, `base` only, warm-up done
before testing, frame log on, boat mission. The report's other settings: DLSS preset 0,
sharpness 0, frame generation multiplier 2, the GTA V style keys off, mouse capture and the
panel on. A guess: the multiplier does nothing without frame generation turned on, which this
run didn't have.

| Span | fps | Median frame | 99 % under | Longest | Over 50 ms | Over 100 ms | Draws | Played | End |
|---|---|---|---|---|---|---|---|---|---|
| last 122 s | 3.8 | 225 ms | 1,432 ms | 2,370 ms | 330 | 313 | 1,935 | 127 s of 193 s | closed normally |

- 225 ms against 156 ms on build 635 at the boat. This run had only 127 s of play, so its
  window started almost at the start of play; the earlier one was the last 122 s of a longer
  run. The two windows may not be the same moment, so this doesn't show build 744 is slower.
  Between the two builds `main` took VIctory-NVIDIA's renderer (pull request #128); the RTX
  5070 Laptop in [its note](2026-11-27-rtx-laptop-8gb-tester-reports.md) was also slower with
  `base` alone after it, in the same place at the same screen size.
- No black or missing parts on the form.
- The tester's words, not a report: their own build of the same version runs more smoothly
  than the launcher's. Turning off the launcher's "texture detail only when shown" made
  characters and scenes load their detail sooner. That fits the guess in the section above if
  the option is levels on demand, which is itself a guess from its name.
  Their overlay's fps matched the fps Leonida shows.
- They recorded videos of this run, of one with the four profiles above, and of a third run.
  The videos are not added here; the second and third runs' reports haven't come in yet.

Not measured: the run with the four profiles and the third run, as reports; whether the fps
both counters show includes generated frames.
