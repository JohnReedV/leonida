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
