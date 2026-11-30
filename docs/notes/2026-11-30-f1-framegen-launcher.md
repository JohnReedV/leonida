# F1 menu: grey rows that change nothing, and settings kept across restarts

A tester on an NVIDIA card set FRAME GENERATION AMOUNT in the F1 menu while frame generation was
not running, and asked how to save F1 settings. Two changes follow.

## Grey rows (leonida-gpu `menu.rs`, `streamline.rs`)

- FRAME GENERATION AMOUNT is drawn grey, and neither keys nor clicks reach it, when frame
  generation does not run and was not asked for at the start (`LEONIDA_FRAMEGEN=1` or
  `LEONIDA_FSR_FRAMEGEN=1`). A line under FRAME GENERATION TYPE says to turn it on in the launcher
  and start again, and the help says the same at more length.
- Asked for at the start and not running (TYPE shows IDLE), the amount stays changeable (the value
  is saved for the next start) and a line says why it waits when the start found out: frame
  generation asked for without DLSS, NVIDIA's or AMD's files not found, DLSS Frame Generation
  without SUBMIT ON A THREAD or THIN LISTS, a card without DLSS Frame Generation, the driver
  refusing it on a card that has it (often hardware GPU scheduling off), or FSR 3 on a card without
  DLSS. These come from what `streamline::init` already learns at the start (`Facts`, two fields
  added: DLSS asked for, line of submissions missing). Otherwise the line says it starts once the
  game is running frames with it.
- PICTURE's DLSS rows are grey the same way while DLSS is not running, with a line saying so.
- A row set outside the game for this start (the launcher's own choices, or by hand) gets a help
  that says the next start goes back to that value. The menu tells such a variable from one the
  start set from its own plan by the names `graphics::note_applied` records.

No switch: none of this changes the picture, the device or what the game is given. Nothing was
measured; the tests build the menu's picture with each state given to it.

## Settings kept across restarts

The path, read in the code: a change calls `switches::set`; `menu::save_when_quiet` writes
`%LOCALAPPDATA%\leonida\settings\switches.json` once changes were quiet for 1.5 s, and closing the
menu writes it at once. At the next start `graphics::load` reads the file (unless
`LEONIDA_SAVED_SETTINGS=0` or `LEONIDA_GRAPHICS_OFF=1`), `resolve_with_saved` puts it under a
variable set by hand and over `leonida.toml` and the profiles, and apps/leonida `graphics::apply`
sets the result as variables, which `switches::live_number` reads first. That part holds; a test
already covered it (`a_menu_change_is_saved_and_resolved_at_the_next_start`).

Where it did not hold:

- **The released launcher (0.4.0) beats the file.** With "My own choices" on, Play sends every
  switch the player set in the launcher as a `LEONIDA_*` variable, live ones included (its list
  tags them "Changes while playing"), and extra lines too. Those count as set by hand, so for
  those switches the next start goes back to the launcher's value whatever F1 saved. The
  launcher's unreleased `feat/game-settings-sync` branch (dbf174d, 6f0988a) moves the switches
  leonida.exe lists into the shared file and stops sending them, and marks an extra line that
  would win; it is based on launcher 0.3.0 and has to be brought onto 0.4.0 before a release.
  It stopped sending them only once its window had asked leonida.exe for that list, so a Play
  pressed before then sent them all again. The launcher branch `fix/f1-settings-kept`, on top of
  it, makes Play ask for the list first (once per build, cached after that). The game now says so
  in the row's help (above).
- **A relaunch kept the first start's values.** When the title relaunches itself
  (`XLaunchNewGame`), the new process inherited everything `graphics::apply` had set, took it for
  variables set by hand, and kept the first start's values over what the menu saved since.
  `apply` now notes what it set (`graphics::note_applied`) and `lifecycle::relaunch` leaves those
  out (`graphics::leave_out_applied`), so the new process works its plan out again from the file.
  Test: `a_relaunch_reads_what_the_menu_saved_since_the_start`, which builds the relaunch's
  command with the same function.
- **Ways out that wrote nothing.** Closing the window (X, Alt+F4) already saved. The title's own
  quit (the CRT's `exit`) and the console ending the game (Ctrl+C, or its window closed)
  did not, so a change in the last 1.5 s before them was lost; both save now. A crash, an abort or
  a lost device still writes nothing past the last quiet save.
