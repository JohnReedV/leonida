# Faces with only eyes and teeth: `LEONIDA_LDS_BOUNDS_EXEMPT` gives named programs more shared memory

`LEONIDA_LDS_BOUNDS_EXEMPT=<16 hex digits>[,...]` names compute programs by their shader hash, as the log
prints it (the first 16 hex digits of the container's BLAKE3). A program it names keeps the host's group
memory, 32 KiB less 1 KiB for the translation's own dwords, instead of the size its header gives, and is
bounded there. Every other program is translated as before. It names no program by default: the programs
are known only by their hashes, and this repository does not carry hashes of the title's programs (C-7).
It is read in `crates/leonida-shader/src/emit/lds_exempt.rs`; `leonida-gpu`'s `host_shader` passes each
container's hash in. The value is part of the shader cache key, so the first run after changing it
translates again.

## Why the bounds are there

`LEONIDA_LDS_BOUNDS` (on unless `=0`, `emit/lower.rs`) came in with VIctory-NVIDIA's crates (#128,
upstream 64d4931b, 2026-11-27). An LDS access past the size in a compute or mesh program's header reads 0
and its write is left out, which the comment where it is applied gives as what the console does. On the host
group memory there is undefined, and right behind the program's dwords lie the translation's own: the
exchange dwords of a console wave run as two host waves, the wave counter and the meeting counters. The
case it was written for is the cloud pass's sort of its ray tiles: 31 of its 32 groups clear and read up to
32 KiB behind their 2.5 KiB.

With the bounds off for every program, the submitting thread waited 71 ms a frame for the card against
about 1 ms with them, and the frame rate halved (RTX 5080, from the comments of VIctory-NVIDIA 9eb44fa6
and 73cb080d; resolution and CPU not given). Why it costs that much is a guess: writes that land in the
meeting counters make host waves spin through their polls.

## What went wrong

VIctory-Neo 5560d1c (a cherry-pick of VIctory-NVIDIA 9eb44fa6): the face network's compute programs (matrix
products, dot products and reductions) and the two programs that rebuild the face's normals from its blend
shapes use shared memory past their header's size. Held to it, their results are zeros, and faces are drawn
with only the eyes and teeth. Neo turns the bounds off for 25 programs it names by hash, by default.
VIctory-NVIDIA #2368 (73cb080d, merged as dade61e4) made the entries whole hashes rather than prefixes and
had `with_program` put back the thread's earlier program, also when a translation panics.

Neo's figures, from its commit message: RTX 5080, Series X build, a 10-minute walk through the opening.
Faces were drawn; the submitting thread waited 1.0 ms a frame for the card (median; 70.9 ms with the bounds
off everywhere); 18.1 fps. Resolution and CPU not given. None of this was measured on Leonida.

## What is different here

- **No built-in list.** The switch is empty by default.
- **The program is widened, not unbounded.** Neo takes a named program's accesses as inside, so those past
  its header go into the translation's dwords behind it or past the end of the host's array (undefined in
  D3D12). Here the program's own memory grows to 7,936 dwords and the bounds stay at that size: the
  translation's dwords (177 at most, for a group of 1,024) move behind it, and nothing passes the array.
  Reads past 31 KiB still give 0. Where Neo got values right from memory past the array, this gives them
  from real memory; where a program needs more than 31 KiB, neither is right.
- **Compute programs only.** Mesh programs keep their header's size. (Upstream has a mesh switch of its
  own, `VICTORY_LDS_MESH_FREE`, because the console puts the vertex and primitive rings behind a mesh
  program's header size; it is not ported here.)
- The code that passes the hash (`with_program`, its restore on unwind, and the parsing of whole 16-digit
  entries) is VIctory-NVIDIA 73cb080d's, renamed. An entry that is not 16 hex digits, `all` or `0` is left
  out, with one line on standard error that counts them without quoting them.

Cost: a named program's group takes nearly all of a host group's memory, so fewer of its groups run at once
on a unit. Not measured. `all` does that to every compute program with LDS: use it only to find programs.

## Other rules weighed

- **Bound every program at the host's maximum.** No list needed, but every compute program with LDS loses
  occupancy, and the cloud sort's reads past its memory would give what the group left there instead of 0.
  Not done.
- **The console's allocation granule.** RDNA 2 encodes LDS in 512-byte units but allocates it in 1 KiB
  ones (from memory of Mesa's `ac_gpu_info.c`, a guess for this console), so a header of an odd number of
  units gets 512 bytes more than it says. That would be the console's own behaviour and cannot lose the
  device, but it helps only programs that pass their size by less than 512 bytes, which nobody has
  checked. Not done; a cheap follow-up if a run shows how far the face programs reach.
- **A rule by how the address is formed** (bound only addresses built from the thread's number in the
  whole dispatch, as the cloud sort's are). It would need an analysis of where each address comes from,
  and a wrong guess draws zeros again. Not done.
- **The size the console really gives.** If its runtime gives a group more than the header (as upstream
  says it does for mesh programs), the right bound is that size. Leonida reads no such size today;
  finding it needs a look at real containers. Not done.

## How a player uses it

1. Get the hashes. Neo's 25 are in its commit 5560d1c (`crates/victory-shader/src/emit/lower.rs`,
   `FACE_PROGRAMS`). Leonida's log names shaders the same way (`crates/leonida-gpu/src/pipeline.rs`), so
   for the same build of the game they are likely the same; not checked.
2. Put them in `gpu-profiles.local.json` beside `leonida.toml` (git ignores it), all in one value:

   ```json
   { "profiles": [ { "name": "faces", "env": { "LEONIDA_LDS_BOUNDS_EXEMPT": "<hash>,<hash>" } } ] }
   ```

   With no `match` and no `opt_in` it applies on every card, as long as no profile list is named. If
   `leonida.toml` has `profiles = [...]` under `[graphics]`, or the game is started with `-Profile` (or
   `LEONIDA_PROFILE`), only `base` and the profiles named there apply: add `faces` to that list, or the
   profile is skipped without a word and faces stay broken. `leonida config --graphics` shows whether the
   value is in use.
3. Start the game as usual. The first run translates every shader again, so it stutters.

`leonida translate` (the census and validator, as well as `--warm`) translates each container with its hash
too, so it checks the same widened translation a run uses.

## Tests

With made-up hashes: parsing (whole hashes only, prefixes and non-hex entries left out, `0` and empty name
none, `all` every program), the widening, a nested `with_program` and one that panics. On the card and
WARP: a group of 64 threads with 512 bytes in its header writes and reads one LDS dword. For a program not
named, the read gives 0 at byte 2048 and at byte 31,740. For a named one it gives the written value at
byte 2048 and at byte 31,740 (its last dword), and 0 at byte 31,744, the first past it, so a named program
is shown to be still bounded rather than unbounded.
