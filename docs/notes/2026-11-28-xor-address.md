# Addresses for the pipe and bank XOR swizzle modes (LEONIDA_XOR_ADDRESS)

The console GPU's XOR swizzle modes (`_X` and `_T`) mix the GPU's pipe and bank configuration into
each address, so they had no addressing here: every copy between one and title memory failed. The
ocean height map the title's CPU reads back (256x256, 32-bit float, written by its wave passes) is
in such a mode, so the copy back could not tile it ("a texture copied back could not be tiled",
`Unsupported`), and in klbf-lab boats sat on the sea bed until it could.

`leonida-formats` now has the block patterns of every GFX10 mode in `texture/patterns.rs`, for the
XOR modes those of the Series X (32 pipes, 8 packers) and the Series S (8 pipes, 4 packers),
generated from Mesa's addrlib (MIT, notice kept) by `texture/generate.rs`. `Layout::for_gpu` and
`Texture::for_gpu` take the pipe configuration and a base swizzle; the copies keep their fixed-size
chunks where a row's bits are ones no column sets, and XOR each run's start otherwise. The modes
without XOR keep the code they had. `4KB_R_X` (no addrlib pattern) and MSAA stay without addressing.

`LEONIDA_XOR_ADDRESS=1` makes the layer's texture layouts and the XG texture computer use the
console's configuration with base swizzle 0. Off by default: wrong addressing would garble every
texture copied in an XOR mode, on every card. Uploads still skip XOR textures, as before.

Ported from klbf-lab ee7081b (PastiiJay; patterns from MiamiGame/XTP 00c60fb and 188d895), where
it is always on. `patterns.rs` is laid out within 100 columns here; the generator writes that
layout. The generator was not run against Mesa's header in this port (no copy here, and nothing is
downloaded); the data is klbf's, unchanged, and the unit tests check it against the hand-written
patterns of the modes without XOR.

## Measured

Nothing in the game yet. Unit tests with layouts made in the test: addrlib's address formula, a
hand-checked `64KB_R_X` row, every element on its own address, copies both ways with odd row
pitches, and the default (no addressing without the switch). To compare on a card: a
`scripts/measure-run.ps1` pair with and without the switch, checking the log's copy-back line, boats
on the water and textures in the shots.
