# A loop whose trip count the program fixes runs it in full, past the stage's loop cap (opt-in)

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
constant has a count no missing data can raise. With `LEONIDA_FIXED_TRIPS=1` such a loop gets its
own trip count as its limit, when that count is above the stage's cap and at most 65,536
(`trips::TRIP_CEILING`), and when it is nested with no other loop (see below). Every other loop
keeps the stage's cap. The analysis is structural: no program list, no hashes.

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

`LEONIDA_FIXED_TRIPS=1`, off by default (read in `trips.rs`, `fixed_trips`). Upstream merged it on
for everyone, but here it might lose the device and nothing has been run on a GPU yet:

- it raises a pixel loop's limit from 128 up to 65,536, 512 times, and the comment at the cap in
  `lower.rs` records that caps of 1,024, 4,096 and 65,536 for every loop lost the card;
- a fixed loop can also leave early on data (a `break` on a value the host has not mirrored): the
  console leaves, the host runs the whole fixed count. The count still bounds it, but it is no
  longer the console's work;
- in a release build the only other way out, `LEONIDA_SHADER_LOOP_LIMIT`, does not exist.

It is part of the shader cache key (`KEYED` in `crates/leonida-gpu/src/shader_cache.rs`), so a
change of it translates every shader again. In a diagnostics build `LEONIDA_SHADER_LOOP_LIMIT`
still names one limit for every loop, which overrides it. The opt-in profile `fixed-trips` in
`gpu-profiles.json` sets it (`-Profile fixed-trips`, or `LEONIDA_PROFILE=fixed-trips`); no match
turns it on. To try it, do the before/after unattended runs `CLAUDE.md` describes with that
profile; turn it on by default only once those show no device loss and a picture closer to the
console.

### Nested loops

A loop's counter starts again at 0 on every entry. A fixed loop of 8,192 around a loop bounded by
data would then run that loop to its cap on each of its 8,192 passes, where before the cap held
the outer loop to 128 (or 4,096 in compute) passes too; the other way round, a data-bound loop that
runs to its cap would run a fixed inner loop of up to 65,536 on every pass. In a pixel program
that is up to 65,536 x 128, about 8.4 million iterations, past the million a pixel that lost the
card. So the exemption only goes to a loop that holds no other loop and sits in none (its body is
the blocks that reach its back edge without passing its header). Two fixed loops one after the
other both run in full. A nest of fixed loops keeps the cap; no real program with a nested shape
is known here, so this costs nothing known.

Not covered and still cut at the stage's cap:

- a count or start read from a constant buffer, user data or memory;
- a counter in a VGPR, or one stepped by anything but an add or subtract of a constant;
- a loop with more than one back edge (a `continue`), or whose test sits in the header with an
  unconditional jump back;
- a loop whose test is a vector compare (`v_cmp`, `s_cbranch_vccz`, `s_cbranch_execz`);
- a fixed count above 65,536;
- a fixed loop inside another loop, or one that holds another loop;
- every loop while `LEONIDA_FIXED_TRIPS` is not `1`.

VIctory-Neo 8e00faa took the other route: a list of program hashes whose pixel loops get a cap of
4,096 whatever their shape. That covers loops of the listed programs that this rule misses, a count
read from a constant buffer included, but only for the listed programs and only up to 4,096, and
Leonida does not keep program hashes in its code. This rule covers every program in every stage,
with the loop's exact count, but only loops of the shape above.

## Tests

`crates/leonida-shader/src/emit/lower_tests.rs`, with made-up programs. Each test sets the switch
for its own thread (`trips::FIXED_TRIPS_FOR_TESTS`); the ones below turn it on unless they say
otherwise.

- `fixed_trip_loops_keep_the_cap_with_the_switch_off`: with the switch off, the pixel loop of
  1,024 iterations keeps 128.
- `a_fixed_loop_nested_with_a_data_bound_one_keeps_the_cap`: in compute (cap 4,096), a fixed
  loop of 8,192 around a loop bounded by a root constant, and the other way round, both keep
  4,096; fixed loops of 8,192 and 12,288 one after the other keep their counts. Without the
  nesting rule the first case would give the outer loop 8,192 (read from the code; the test was
  not run with the rule taken out).
- `fixed_trip_loops_are_part_of_the_key` in `crates/leonida-gpu/src/shader_cache.rs`: the switch
  is in `KEYED`.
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
