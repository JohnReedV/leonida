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
- One run, `base` only, so nothing here says what any switch does on this card.
