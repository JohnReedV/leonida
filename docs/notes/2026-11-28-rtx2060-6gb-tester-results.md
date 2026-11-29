# Cards measured: RTX 2060 6 GB

One tester's report (mimir368) from the report form, as they gave it. Nothing here quotes game
data.

RTX 2060 6 GB (5,945 MB), Ryzen 5 3600X, 32 GB RAM, driver 621.40, Windows 11 Pro 26H2 build
26300. Build unknown (no git). `base` applied (the eight speed switches on), shader warm-up done,
opening cutscene. Screen size not given.

| Span | Frames | fps | Median frame | Longest frame |
|---|---|---|---|---|
| last minute before closing | 32 in 62.6 s | 0.5 | 1,194 ms | 8,032 ms |
| whole run, menus and loading included | 2,490 in 207.0 s | 12.0 | 33 ms | 14,015 ms |

- No crash report (exit code 0). The tester saw missing textures.
- This is the smallest card reported so far, and the first with 6 GB. The 8 GB NVIDIA cards in
  the notes already run short of room for the title's textures (see
  [../fork-notes.md](../fork-notes.md), "Where the 8 GB goes"), so missing textures on 6 GB fit
  that (a guess: no memory figures came with the report).
- 1,194 ms in the opening cutscene is slower than every NVIDIA card with figures there, and
  close to the RTX 3060 Ti 8 GB's 514 to 1,064 ms in the prologue (same fork-notes section),
  on another build. A Turing card is also older than the cards measured so far; nothing here
  separates its age from its memory.
- The run was short (207 s with menus and loading), so the last minute was early in the game.
- One run, switches on only, so nothing here says what any switch does on this card.
