# Cards measured: RTX 3070 Ti Laptop 8 GB, `nvidia-8gb` off and on

One tester's report (hyilusha) from the launcher's setting test, as they gave it. Nothing here
quotes game data.

RTX 3070 Ti Laptop GPU 8 GB (8,017 MB), Ryzen 9 6900HX. Release build 625, version 0.1.0,
commit `b89f2af` on `main` (so it has the constant buffer view fix,
[S-6 note](2026-11-27-cbv-64k-limit.md)), launcher 0.3.0, frame log on. The script's block came
through cut off after the card's name, so the driver, RAM, Windows build, screen size and
whether the shader warm-up ran are not known. Prologue, in the prison. The launcher chose the
order: `base` with `nvidia-8gb` first, then `base` alone. Figures are for the last 2 minutes of
each run (125 s and 120 s of play).

| Run | fps | Median frame | 99 % under | Over 50 ms | End |
|---|---|---|---|---|---|
| `base` and `nvidia-8gb` (first) | 4.0 | 209 ms | 913 ms | 468 | closed normally |
| `base` (second) | 4.3 | 164 ms | 1,733 ms | 503 | closed normally |

- With the profile the median was 45 ms (27 %) longer. Its long frames were shorter, though:
  99 % of frames under 913 ms against 1,733 ms without it.
- One pair, and the profile ran first. The tester says the second run was about 2 fps faster
  and loaded faster. A guess: the second run gained from caches the first one filled (shaders
  or pipelines translated during play), which would count against the profile here. A pair in
  the other order would tell.
- No crash report in either run. The tester felt about the same speed, saw a different
  picture with the profile, and no black or missing parts.

So `nvidia-8gb` has now been measured on three 8 GB NVIDIA cards: it shortened the frame on the
RTX 3060 Ti 8 GB ([its note](2026-11-27-nvidia-8gb-pair.md)), gave nothing on the RTX 4060 Ti 8 GB
([its note](2026-11-27-rtx4060ti-8gb-switch-tests.md)), and was slower here. It stays opt-in.

Not measured: a pair in the other order, or a second pair; the driver and whether the warm-up
ran.
