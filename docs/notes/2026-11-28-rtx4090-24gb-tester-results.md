# Cards measured: RTX 4090 24 GB

One tester's report (4words) from the report form, as they gave it: the baseline half of a pair
(`pair=1`, `kind=baseline`, no setting changed). Nothing here quotes game data.

RTX 4090 24 GB (24,138 MB), Core i9-13900KF (the form said i9-11900KF; the tester confirmed the
13900KF), 64 GB RAM, driver 621.01, Windows 11 Pro 26H2 build 26300, screen 5120x1440 at
240 Hz (the render size is not in the report). Release build 623, version 0.1.0, commit
`36aa56b` on `main` (2026-11-28), so it has the constant buffer view fix
([S-6 note](2026-11-27-cbv-64k-limit.md)). `base` applied, shader warm-up done before testing,
frame log on.

Where: still in the opening cinematic, just after the player character leaves the house.

| Span | fps | Median frame | 99 % under | Longest frame | Over 50 ms | Over 100 ms | Draws |
|---|---|---|---|---|---|---|---|
| last 123 s of a longer run | 2.5 | 122 ms | 4,039 ms | 4,954 ms | 247 | 193 | 1,293 |

- The game closed normally, no crash report. The tester saw no black or missing parts.
- The median says a usual frame takes 122 ms (about 8 fps), but the average is 2.5 fps, about
  400 ms a frame: frames of several seconds (99 % under 4,039 ms) take most of the time. So here
  the long frames, not the usual frame, are what the player feels.
- 122 ms is close to the RTX 5080 16 GB on the same screen size (100 to 119 ms usual frame in the
  room after the corridor, [S-6 note](2026-11-27-cbv-64k-limit.md)), and to the RTX 3080 10 GB's
  150 ms in the prologue ([its note](2026-11-27-rtx3080-10gb-tester-results.md)). The scenes
  differ, so these are rough. A card this much faster than a 3080 not giving a shorter frame
  reads as the frame waiting on something other than the card (a guess).
- The driver, 621.01, is the oldest one reported, as on both RTX 3060s.
- The rest of the script's line, resent by the tester: 4.1 fps and a 114 ms median over what
  the names suggest is the last 60 s (`fps60`, `med60`; a guess from the names), 1,293 draws over
  the whole run as in the window, 228 s played in a 370 s run, closed normally with exit code 0,
  no device removed, no crash.
- The second half of the pair, with a setting changed, has not come in yet.
