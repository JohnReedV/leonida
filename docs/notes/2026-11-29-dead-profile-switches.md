# Profile switches nothing reads, taken out, and a check that every profile switch has a reader

Since the renderer swap (pull request #128, 2026-11-28) the gpu, shader, hle and formats crates are
VIctory-NVIDIA's. Seven switches that `gpu-profiles.json` set were read only by `main`'s old crates,
so they have done nothing since. No Rust code under `crates/` or `apps/` names them outside tests:

| Switch | Set by | `[graphics]` key |
|---|---|---|
| `LEONIDA_QUEUE2=1` | `base` | `queue2` |
| `LEONIDA_COPY_PLAIN=1` | `base` | `copy_plain` |
| `LEONIDA_BACK_OWN_VIEW=1` | `base` | `back_own_view` |
| `LEONIDA_INDIRECT_GATHER=1` | `base` | `indirect_gather` |
| `LEONIDA_ASYNC_PRESENT=1` | `nvidia-8gb` | `async_present` |
| `LEONIDA_WINDOW_UPLOAD=1` | `card-windows` | `window_upload` |
| `LEONIDA_READBACK_ORDER=1` | `readback-order` (opt-in, in the `proton` preset) | - |

They still showed in `leonida config --graphics` and in testers' reports as if they were on, and
[the nvidia-base note](2026-11-28-nvidia-base.md) already said four of them were read only by `main`'s
crates.

## What changed

- The seven are out of the catalog. `base` now sets `ASYNC_SUBMIT`, `INDIRECT_WINDOW`, `JOIN_PARTS`
  and `CARD_REHASH_RUNS`. Each profile's `measured` text says what it was measured with and when the
  switch was taken out. `readback-order` stays as a profile that sets nothing: an unknown profile name
  is an error, so a config or `LEONIDA_PROFILE` that names it, or the `proton` preset, still loads.
- `LEONIDA_JOIN_PARTS=1` stays in `base`. `crates/leonida-gpu/src/host.rs` reads it, and 1 is also
  what that code does without it, so it changes nothing either. It is not dead, though: `nvidia-swap`
  sets it to 8.
- The six `[graphics]` keys are not in `leonida.example.toml` any more and set nothing. A file that
  still has one loads as before (the section otherwise refuses unknown keys), with a line on standard
  error that the key is ignored. Any value is taken, so `queue2 = 4`, which used to be refused, loads.
- `cargo xtask policy`, and a test in `xtask`, now fail when a profile sets a `LEONIDA_*` switch whose
  name no Rust file under `crates/` or `apps/` has as a literal outside tests and comments. Every
  reader in the tree takes the whole name that way. `leonida-core`'s `graphics.rs` and `switches.rs`
  name switches without reading them, so they don't count.

## Measured

Nothing was run: the switches did nothing, so a run with and without them measures the same code.
The figures in the profiles' `measured` texts from before #128 were taken with these switches on, on
the old renderer. `nvidia-8gb`'s RTX 5070 Laptop pair (on 0996bc3, after #128) measured the 512 MB
staging alone.
