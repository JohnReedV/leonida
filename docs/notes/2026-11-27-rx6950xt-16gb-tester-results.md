# Cards measured: RX 6950 XT 16 GB

Two reports from one tester (Red) from the report form, as they gave them. Nothing here quotes
game data.

Radeon RX 6950 XT 16 GB (16,337 MB), Core i7-13700K, Adrenalin 26.11.2. RAM, Windows build,
build of Leonida Legacy, speed switches, shader warm-up and scene were not given in either
report.

| Run | Span | Frames | fps | Median frame | Longest frame |
|---|---|---|---|---|---|
| 1 | last minute before closing | 500 in 60.9 s | 8.2 | 125 ms | 1,030 ms |
| 1 | whole run, menus and loading included | 1,849 in 232.7 s | 7.9 | 33 ms | 4,055 ms |
| 2 | last minute before closing | 278 in 62.9 s | 4.4 | 209 ms | 1,124 ms |
| 2 | whole run, menus and loading included | 2,100 in 320.9 s | 6.5 | 34 ms | 8,172 ms |

- No crash report in either run (exit code 0). The tester saw the game very slow in run 1, and
  missing textures and slow in run 2.
- Both runs were short (4 and 5 minutes with menus and loading), so they likely ended in the
  opening scenes (a guess). The two medians, 125 and 209 ms, can't be compared with each other
  without knowing where each run was.
- This is the second AMD card with frame figures. The RX 9070 XT in
  [its note](2026-11-27-rx9070xt-16gb-tester-results.md) had a 1,993 ms median in the first room
  on an unknown build with local changes; these medians are about ten times shorter, close to the
  NVIDIA cards' 130 to 250 ms in the first rooms. Different cards, builds and maybe scenes, so
  that doesn't say whether the 9070 XT's figure is the card or the build.
- Nothing here says what any switch does on this card.
