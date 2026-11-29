# Cards measured: RTX 5070 Laptop 8 GB, RTX 4070 Laptop 8 GB

Two testers' reports from the report form, as they gave them. Nothing here quotes game data.

RTX 5070 Laptop GPU 8 GB (7,891 MB), Core Ultra 9 275HX, 31 GB RAM, driver 621.14, Windows 11
Home 26H2 build 26300, tester vladisthelad. Build unknown (no git). `base` applied (the eight
speed switches on), shader warm-up done; the scene was not given.

| Span | Frames | fps | Median frame | Longest frame |
|---|---|---|---|---|
| last minute before closing | 847 in 61.2 s | 13.8 | 66 ms | 642 ms |
| whole run, menus and loading included | 5,563 in 883.5 s | 6.3 | 33 ms | 11,180 ms |

- No crash report (exit code 0). One run, switches on only, so nothing here says what the
  switches do on this card.
- 66 ms is the shortest last-minute median reported so far, but with no scene given it may not
  be world frames (the menus sit at 33 ms). A rerun in the first gameplay area would tell.

Two more runs from the same tester, 2026-11-28: same laptop and driver, shader warm-up done, the
speed switches off (the script's "no") in both, walking in the prison cell at the start of the
prologue (given in chat; the reports' fields say only "Y"). The tester reports the build as the
same as before; it says unknown (no git). Run 3 was meant to add `nvidia-8gb`, but its report
lists the switches off and neither of that profile's two switches, so it ran the same settings
as run 2.

| Run | Span | Frames | fps | Median frame | Longest frame |
|---|---|---|---|---|---|
| 2 | last minute before closing | 82 in 63.5 s | 1.3 | 588 ms | 3,136 ms |
| 2 | whole run, menus and loading included | 2,327 in 278.2 s | 8.4 | 33 ms | 5,763 ms |
| 3 | last minute before closing | 95 in 65.0 s | 1.5 | 578 ms | 2,177 ms |
| 3 | whole run, menus and loading included | 5,861 in 366.2 s | 16.0 | 33 ms | 3,566 ms |

- No crash report in either (exit code 0).
- Two runs with the same settings in the same place came out at 588 and 578 ms, so on this
  laptop in the cell a run varies by about 10 ms. The whole-run figures differ more (8.4 and
  16.0 fps) because they count menus and loading.
- The tester says another fork, trustno1-coder/VIctory-NVIDIA (UP-5 in `TODO.md`), gives them
  about 20 fps on this laptop, and about 60 with frame generation on top. Their words, not a
  report: no scene or frame times came with it.
- 588 ms with the switches off against 66 ms with them on, but the first run's scene is not
  known, so the two can't be put side by side. If the first run was in the same cell, the
  switches would be worth about nine times the frame rate here; that is a guess until a run
  with them on in the cell.
- With the switches off the script sets `LEONIDA_GRAPHICS_OFF=1`, which leaves out every
  profile, `profiles = ["nvidia-8gb"]` in `leonida.toml` included. So a second run with the
  switches off and that line added would be the same settings as this one.

Two more runs from the same tester, 2026-11-29: same laptop, driver and download, shader
warm-up done, the speed switches on, the same cell (asked for; the reports' fields again say
only "Y"). Run 5 was meant to add `nvidia-8gb`, but its report lists only the eight `base`
switches. The report lists every switch the run used, profiles included
(`scripts/measure-gta6.ps1` takes them from the resolved settings), so the profile did not
apply: both runs are `base`. A guess at why: a download older than the profile, or the line not
saved.

| Run | Span | Frames | fps | Median frame | Longest frame |
|---|---|---|---|---|---|
| 4 | last minute before closing | 139 in 64.6 s | 2.2 | 361 ms | 4,220 ms |
| 4 | whole run, menus and loading included | 4,054 in 329.5 s | 12.3 | 33 ms | 6,791 ms |
| 5 | last minute before closing | 175 in 62.4 s | 2.8 | 327 ms | 1,135 ms |
| 5 | whole run, menus and loading included | 2,453 in 279.8 s | 8.8 | 33 ms | 10,433 ms |

- No crash report in either (exit code 0).
- In the same cell, `base` gave 361 and 327 ms against 588 and 578 ms with the switches off:
  about 40 % shorter, two runs each. So `base` helps on this laptop, as it should. The run 1
  figure of 66 ms was not in the cell.
- The two `base` runs differ by 34 ms, more than the 10 ms between the two switches-off runs.
- Nothing here says what `nvidia-8gb` does on this card.
- The tester asked how frame generation will come to this fork. The `dlss-framegen` profile
  on `main` has it (DLSS frame generation on RTX 40 and 50, FSR 3 elsewhere), with the files
  from `scripts/get-nvidia-dlss.ps1`. Their download has no build number, so whether it has
  that profile is not known.

A pair the launcher ran, same tester, 2026-11-29: release build 751, commit `0996bc3` on `main`,
launcher 0.4.0, same driver, 2560x1600 at 165 Hz, warm-up done before testing, frame log on, no
other settings. The launcher chose the order: `base` with `nvidia-8gb` first, then `base` alone.
Build 751 has the same eight switches in `base` and the same two in `nvidia-8gb` as the
profiles described above. Figures are for the last 121 s of play in each run.

| Run | fps | Median | 99 % under | Longest | Over 50 ms | Draws | Last minute | Played | End |
|---|---|---|---|---|---|---|---|---|---|
| `base` and `nvidia-8gb` | 2.8 | 121 ms | 3,667 ms | 5,592 ms | 199 | 2,056 | 1.6 fps, 534 ms, 13 draws | 156 s of 293 s | froze, stopped after 4:53 |
| `base` | 5.7 | 33 ms | 1,265 ms | 1,785 ms | 168 | 3,420 | 9.8 fps, 33 ms, 3,290 draws | 238 s of 388 s | closed normally |

- The run with the profile froze on the black title card at the start of the prologue, as it
  faded, and the launcher stopped it (exit code 1, no crash report, the device not removed).
  Its last minute had 13 draws, the title card, so its figures are mostly that card and say
  nothing about the profile's frame time. The freeze may or may not come from the profile:
  one run, and the RTX 4060 Ti 8 GB froze once with `base` alone
  ([its note](2026-11-27-rtx4060ti-8gb-switch-tests.md)).
- The tester said the `base` run was in the cell at the start of the prologue. Its median was
  33 ms, against 327 and 361 ms with `base` there on the older download. The second pair below
  had `base` at 585 ms in the cell on the same build, so the 33 ms window was not cell play.
  Asked afterwards, the tester said they were in a cutscene at the end of that run, and
  cutscenes run near 30 fps. The tester saw decent textures in this run.
- The form says black or missing parts in one run; a guess from the tester's words that this
  is the black title card of the frozen run.

A second launcher pair, same tester, build and settings, 2026-11-29, the warm-up done earlier
with the same executable. The launcher put `base` first this time. Both runs ended in the
prologue cell, in the tester's words. Figures are for the last 120 s and 124 s of play.

| Run | fps | Median | 99 % under | Longest | Over 50 ms | Draws | Last minute | Played | End |
|---|---|---|---|---|---|---|---|---|---|
| `base` | 1.7 | 585 ms | 696 ms | 751 ms | 202 | 4,370 | 1.7 fps, 568 ms | 210 s of 395 s | closed normally |
| `base` and `nvidia-8gb` | 1.5 | 559 ms | 2,178 ms | 4,523 ms | 191 | 5,228 | 1.8 fps, 550 ms | 213 s of 271 s | closed normally |

- No gain from `nvidia-8gb`: 585 against 559 ms, within the 10 to 34 ms the earlier runs in the
  cell varied by. Its long frames were worse (99 % under 2,178 ms against 696 ms), one pair.
- This run with the profile did not freeze, so the freeze in the first pair is once in two.
- `base` on build 751 at 2560x1600 gave 585 ms in the cell. On the older download `base` gave
  361 and 327 ms there, and 588 and 578 ms with the switches off. The older script did not
  report the screen size; asked afterwards, the tester said those runs were at 2560x1600 too,
  so the screen size doesn't explain it.
- The older download was in use by 2026-11-28 morning. That evening `main` took the gpu,
  shader, hle and formats crates of VIctory-NVIDIA (pull request #128), so on build 751 the
  eight `base` switches run on another renderer. The `nvidia-swap` profile holds the switches
  that renderer's own launcher turns on; `base` alone on it has not been measured on any card.
  A guess: `base` alone is slower on the new renderer here, and `nvidia-swap` is what it
  needs. A pair with and without `nvidia-swap` in the cell would tell.
- No crash report in either, no black or missing parts on the form. The tester felt no
  difference and saw a different picture with the profile.

So `nvidia-8gb` has now been measured on four 8 GB NVIDIA cards and helped on one, the RTX 3060
Ti 8 GB. It stays opt-in.

Not measured: `base` against `base` with `nvidia-swap` in the cell on build 751.

RTX 4070 Laptop GPU 8 GB (7,948 MB), Core i7-13700H, driver 621.24, tester rushbcykab. Crash
report, "just launch the game"; profiles and build not given. Asked afterwards, the tester said
the shader warm-up was done "for both" of their runs:

- The picture was white at the start of the opening cutscene. After it most surfaces were black
  and only a few small parts of a character (hair, eyes, a held phone) were drawn, at about
  2 fps, and then the game crashed.
- So this is not the RTX 3060 Ti 8 GB's black first room without the warm-up (R-2,
  [../fork-notes.md](../fork-notes.md), "Cards measured: RTX 3060 Ti 8 GB"). The RTX 3080 10 GB
  in [its note](2026-11-27-rtx3080-10gb-tester-results.md) showed the same, only hair, eyeballs
  and the inside of the mouth, after the warm-up and with 10 GB. That on 8 GB the title asks for
  more texture data than the card holds may still add to it; neither card says how much. The
  crash itself needs the `crashes.log` lines (addresses only) to say more; none were sent.
