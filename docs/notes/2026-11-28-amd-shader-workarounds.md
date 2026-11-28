# Four workarounds for AMD's shader compiler, each behind its own switch

AMD's D3D12 shader compiler (`amdxc64.dll`) crashes on, or computes wrong values for, some
programs the translator writes that NVIDIA and WARP take. klbf-lab ships four workarounds, always
on there. Here each has its own switch, off unless set to `1`, all in `leonida-shader`'s
`emit/amd.rs`, and only the opt-in `amd` profile of `gpu-profiles.json` sets them:

- `LEONIDA_ANNOTATE_LOCAL=1`: an `annotateHandle` is reused within its block only, so each block
  annotates its own handle (`emit/bitcode/opt.rs`). Reused across blocks, the compiler ended the
  process with an access violation on compute programs that use a heap handle in several blocks.
  From klbf-lab 556982b (mynzjerko).
- `LEONIDA_SIZE_HANDLE=1`: a buffer's size read from its descriptor as a number is asked through a
  heap handle of its own, marked non-uniform. Through the uniform handle the buffer's loads use, the
  compiler read a null pointer (RX 9070 XT, driver 32.0.32029.2010) on five of the title's compute
  programs. A descriptor loaded per lane keeps its handle. From klbf-lab 366be7e (PastiiJay), the
  same fix as 6c62278 (IxMxAMAR), both fxceless/victory-fork #1213; ported once.
- `LEONIDA_I64_SPLIT=1`: 64-bit integer compares are done on their two dwords: the high dwords
  decide (signed for i64), equal ones leave it to the low dwords. AMD's compiler orders 64-bit
  integers as if their dwords were swapped (RX 9070 and gfx1036). From klbf-lab 0e3a52c
  (PastiiJay, upstream VIctory #1599). Literals of signed 64-bit operands are sign-extended, as this
  tree's `src64` reads them.
- `LEONIDA_NAN_GUARD=1`: a float a pixel program exports to a colour target loses every NaN (made
  0) and infinity (made +-65504); typed image and buffer stores lose the NaN the GPU makes
  (0x7FC00000) and infinities, so integer bits still pass. One bad pixel no longer stays in a
  history blended into every frame (purple blocks on AMD in klbf-lab). Raw buffer stores are left
  alone. From klbf-lab 038c455 (PastiiJay), where it is on unless `0`.

All four change the translation, so `leonida-gpu`'s shader cache keys on them
(`shader_cache::KEYED`): a change of any of them translates every shader again on the next run.

## Measured

Nothing on an AMD card: we have none. On an RTX 3080 12 GB (driver 621.24, Ryzen 7 7800X3D) the
unit tests pass: the annotation stays in its block with the switch and is reused without it; the
64-bit compares give the right order for values whose two orders disagree, with and without the
split, on the card and on WARP; the size query's program validates and compiles both ways and the
switch changes it; a colour export gets the guard only with the switch and validates. Nothing was
run in the game. On an AMD card: a `scripts/measure-run.ps1` pair with and without
`-Profile amd`, checking for compiler crashes and purple blocks.
