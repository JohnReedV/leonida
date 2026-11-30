# A loop whose trip count the program fixes runs it in full, past the stage's loop cap

Ported from trustno1-coder/VIctory-NVIDIA 1d536280 and its follow-up 04ad9975 (both by
CowboyBingus, merged upstream as ff6f5e64), renamed and fitted to
`crates/leonida-shader/src/emit/lower.rs`. Leonida's shader crate came from VIctory-NVIDIA df2daaf
(274c188), which is older than 1d536280, so it did not have this yet.

## What changed and why

The emitter cuts a loop short after a fixed number of iterations per entry: 128 in a pixel
program, 256 in a vertex or mesh program, 4,096 in compute. The cap is there for loops whose count
comes from data the host has not mirrored yet, which once ran to a far larger cap in every lane
and lost the card. It also cut loops that are long on purpose. The pixel programs that fill the
environment BRDF lookup table take 1,024 samples a texel, unrolled to loops of 256 and 512
iterations; cut at 128 the table is never written in full and indirect light comes out darker
than on the console (VIctory-Neo 8e00faa measured half to two thirds of the console's).

A loop whose counter starts from a constant, steps by constants and leaves on a compare with a
constant cannot run away on missing data. Such a loop now gets its own trip count as its limit,
when that count is above the stage's cap and at most 65,536 (`trips::TRIP_CEILING`). Every other
loop keeps the stage's cap. The analysis is structural: no program list, no hashes.

What counts as a fixed trip count (`crates/leonida-shader/src/emit/trips.rs`, `constant_trip`):

- the loop has one back edge, from a block that ends in `s_cbranch_scc0` or `s_cbranch_scc1`;
- SCC comes from an `s_cmp_*` or `s_cmpk_*` (`_i32` or `_u32`) of an SGPR with a constant, on
  either side;
- that SGPR is a phi of the loop header, plus constants; it enters as the same constant from every
  other predecessor and comes back as itself plus constants (`s_add`/`s_sub` `_i32`/`_u32`,
  `s_addk_i32`);
- a constant is an inline constant, a literal, a SOPK immediate, or an SGPR that an `s_mov_b32` or
  `s_movk_i32` of one of those wrote.

The count is found by stepping the counter until the branch leaves, so counting down, swapped
operands, signed compares and a bound the counter never meets (which keeps the cap) all come out
right. The analysis lives in its own file because `lower.rs` is within a few KiB of the policy's
512 KiB limit.

## Switch

None; it is on for everyone, as upstream merged it. The cap protects against loops that run away
on data the host does not have; a loop of fixed count runs exactly the iterations the console
runs, so it cannot run away that way. In a diagnostics build, `LEONIDA_SHADER_LOOP_LIMIT` still
names one limit for every loop, this one included, which turns the exemption off for a test.

Not covered and still cut at the stage's cap:

- a count or start read from a constant buffer, user data or memory;
- a counter in a VGPR, or one stepped by anything but an add or subtract of a constant;
- a loop with more than one back edge (a `continue`), or whose test sits in the header with an
  unconditional jump back;
- a loop whose test is a vector compare (`v_cmp`, `s_cbranch_vccz`, `s_cbranch_execz`);
- a fixed count above 65,536.

VIctory-Neo 8e00faa took the other route: a list of program hashes whose pixel loops get a cap of
4,096 whatever their shape. That covers loops of the listed programs that this rule misses, a count
read from a constant buffer included, but only for the listed programs and only up to 4,096, and
Leonida does not keep program hashes in its code. This rule covers every program in every stage,
with the loop's exact count, but only loops of the shape above.

## Tests

`crates/leonida-shader/src/emit/lower_tests.rs`, with made-up programs:

- `a_loop_of_constant_trip_count_runs_every_iteration`: a pixel loop of 1,024 iterations (and 512,
  256 and 128) keeps its count; a short loop keeps 128; 2^16 is allowed and 2^16 + 1 is not; a
  bound the counter never meets keeps the cap. With the exemption taken out, the 1,024 case
  fails at 128.
- `a_loop_bounded_by_data_keeps_the_cap`: a bound loaded from memory or read from a root constant
  keeps the cap; the same bound in an SGPR written by `s_movk_i32` runs the loop in full.
- `constant_trips_count_down_swap_and_compare_signed`: from 04ad9975.

## Measured

Nothing on a GPU. These are translation tests only: no run of the game, no frame shot, no frame
time. Whether the other programs that fill the table have the same loop shape is not known here.
