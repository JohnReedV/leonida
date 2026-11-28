# C-7: names of the title's shader programs out of two `leonida-gpu` files

Four doc comments in `leonida-gpu` named shader programs of the title, against the first hard rule in
`CLAUDE.md`: two in `pipeline.rs` (on `LEONIDA_BVH_HOLD`, one with the program's hash beside its name)
and two in `draw.rs` (on the decoration-bake table and on `LEONIDA_LIST_SLOTS`). They are gone, and the
hash with them; the sentences around them say the same without them. No code changed, so nothing was
measured. They came in with three older commits and are still in `main`'s history; the history was not
rewritten.

## What is left

Found by shape only: words of the form `CS_`, `PS_`, `VS_` or `GS_` followed by mixed case, and 16-digit
hex runs in quotes or backticks. A shape does not say whose a word is (some may be our own entry points or
format names), so each needs a look before it goes.

- **Name-shaped words in code:** `leonida-game` (`sgd5.rs`, 5), `leonida-gpu` (`cardmeter.rs`, 3;
  `descriptor/host.rs`, 1) and `leonida-shader` (`emit/container.rs`, `emit/control.rs`,
  `emit/lower.rs`, `emit/own_bits.rs` and `emit/wave.rs`, 1 each; `emit/wave64_tests.rs` and
  `resource.rs`, 2 each).
- **In docs:** `docs/fork-notes.md` (18), `docs/notes/2026-11-27-wave32-far-early-outs.md` (5) and the R-7
  row of `TODO.md` (2).
- **Hashes of the title's programs in code:** in `leonida-gpu/src/draw.rs`, the decoration-bake table (4;
  it picks programs by hash in every build) and the walls trace's culling table (9, each beside a label
  whose origin a shape check cannot tell), and one in a comment in `pipeline.rs` (on
  `LEONIDA_SKIP_PIPELINES`). Quoted hex runs of the same shape are also in
  `docs/notes/2026-11-27-wave32-far-early-outs.md` (1) and `docs/notes/2026-11-27-wave64-lds-single-wave.md`
  (4).

Comments and docs can simply lose them. Code that finds a program by name or hash should read it at run
time from a `LEONIDA_*` switch, the way UP-5's `LEONIDA_AMBIENT_PROGRAMS` takes a 16-digit hash or a name,
with made-up values in its tests. The decoration-bake table changes what every run draws, so moving it
needs a run before and after.

## Hashes and digests on `main`, 2026-11-28

A second look, on `main` after #136, now that #128 has brought in VIctory-NVIDIA's crates. Searched
for quoted hex runs of 16 digits or more, bare 16-digit hex words, 16-digit `0x` literals and
comparisons with 16-byte literals, then read each hit. Counts are occurrences; the values are left
out on purpose. This list replaces "What is left" above, names included: #128 took the names out
of most files named there (two of the files are gone, the others' comments were reworded).

- **Name-shaped words**, found by the shape above (plus `MS_`, which finds no more): in code,
  `leonida-game/src/sgd5.rs` (2; 5 if a lowercase letter may follow the underscore) and
  `leonida-shader/src/emit/lower_tests.rs` (1, in a comment beside one of the hashes counted under
  Tests below). The `sgd5.rs` ones name records its tests build themselves and look made up (a
  guess); the one in `lower_tests.rs` looks like the title's. In docs, the same 3 as before:
  `docs/fork-notes.md` (18), `docs/notes/2026-11-27-wave32-far-early-outs.md` (5) and the R-7 row
  of `TODO.md` (2).
- **Code that compares against them**, so each changes what a run does or prints:
  - `leonida-gpu/src/draw.rs`: `BAKE_PIXEL_SHADERS` (7) and `BAKE_GEOMETRY_SHADERS` (2), read by
    `is_bake_draw`, with the doc comment above `BAKE_GEOMETRY_SHADERS` repeating its two; the `CULL`
    table in `walls_census` (9); `native_frontend_viewport`, which compares stage hashes with 2.
  - `leonida-gpu/src/pipeline/make.rs`: `WATER_LIGHT` (2), used by `left_out`, and the list in
    `scene_input` (6).
  - `leonida-gpu/src/streamline.rs`: `INTERFACE_COMPOSITE` (2), the frame-generation composite check
    in `before_target_draw`.
  - `leonida-shader/src/emit/mod.rs`: in `emit_once`, `scene_kernel` compares the container's digest
    with 16-byte literals (6: five for 64-thread groups, one for 128).
- **Comments only:** `leonida-gpu/src/draw.rs`, in `ambient` on stencil-plane views (1);
  `leonida-gpu/src/host/card_steps.rs`, the doc comment on `stage` (4);
  `leonida-gpu/src/indirect.rs`, the doc comment on `widest` (2); `leonida-gpu/src/picked.rs`, the
  module comment (1); `leonida-shader/src/emit/lower.rs`, the doc comment on `raw_twin` (1);
  `leonida-shader/src/emit/mod.rs`, the doc comment on `emit` (1).
- **Tests:** `leonida-shader/src/emit/lower_tests.rs`, comments in
  `packed_elements_behind_another_take_the_first_free_dword` (3); `leonida-gpu/src/copystat.rs`,
  `commands_are_named_by_their_pipeline`, which parses a listing line with 3 hash-shaped values.
  Those 3 appear nowhere else in the tree, and the shape does not say whether they were copied from
  a frame listing or made up (a guess: copied).
- **In docs:** `docs/notes/2026-11-27-frame-generation.md` (2, the interface composite),
  `docs/notes/2026-11-27-wave32-far-early-outs.md` (6) and
  `docs/notes/2026-11-27-wave64-lds-single-wave.md` (8).
- **No longer there:** the hash in the comment on `LEONIDA_SKIP_PIPELINES` in `pipeline.rs`. That
  file's test and the tests in `ambient.rs` use made-up values.
- **Not counted:** the checksums in `Cargo.lock` and `skills-lock.json`, the SHA-256 of downloads in
  `scripts/` and `apps/leonida/src/mfg.rs`, standard test vectors (SHA-256 in `streamline.rs`, MD5
  in `emit/container.rs`), the hex alphabet in `rpcrt4.rs`, the console id in `xsystem.rs`, and our
  own constants: hash mixing, random seeds, float bit patterns, the FNV pins of our own bitcode
  output in `emit/bitcode.rs` and the x86 byte compares in `leonida-loader`.

Outside C-7 but found on the way: `apps/leonida/src/upscaler_path.rs` (from VIctory-NVIDIA) holds
the start of the retail executable's SHA-256 in a comment and, going by its field names, the bytes
it expects at the sites it patches; a comment in `leonida-gpu/src/shadow.rs` gives an address in
the title. Neither is a shader hash. They need their own look against the first hard rule.
