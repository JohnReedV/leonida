# P-9: restore bounded code tables under Proton

The renderer replacement removed the implementation of `LEONIDA_CODE_TABLE_CHUNKS`,
although the opt-in `nvidia-code-tables` profile and its earlier measurements remained.
This restores the lowering from `16595e884ff492961fe0c272e07c2ed49302b607` in the current
emitter and includes the switch in the translation-cache fingerprint again.

Tables larger than 16 KiB use arrays of at most 1,024 dwords when the switch is enabled.
Every original byte remains addressable. Wrapping subtraction, dword alignment and the
existing last-word clamp are unchanged. The last short array clamps even unselected loads.
The switch stays off by default: selecting among chunks can cost additional loads.

Authored tests execute the emitted address/load/select instructions for every byte of nine
table lengths, at three bases, with both switch values. They check the bounds of every load,
including discarded operands, underflow and address wrap. A separate comparison checks
byte-identical bitcode against the previous lowering for switch-off tables and small tables
in both modes. A cache-key regression ensures translations from the two modes are separated.

## Validation

Measured on RTX 5090, NVIDIA 580.173.02, i9-14900KS, 64 GB RAM, Pop!_OS 22.04,
Proton 11.0, on 2026-11-28. Comparison base: `e57a26a`; tested implementation: `be59321`.
Both runs used Series X, a 3840 x 2160 swap chain, the same initial copied save, and
`nvidia-swap` with readback ordering, wave64 groups and fence diagnostics enabled.
The same local vkd3d-proton build, including the previously tested custom-heap fix and
native fence observer, was used for both. No native shader-compiler changes were involved.
This is one NVIDIA/Proton configuration, not a claim about other cards or stock Proton.

Both translation caches were warmed separately before running the title: 25,760 shaders
translated, 225 unsupported. In compile-only native probes, main created 0/6 of the affected
pipelines and the candidate created 6/6; both versions passed DXIL and SPIR-V validation
for all six. The candidate also had no host-pipeline refusals in the live runs.

Unattended, offline diagnostics runs reached the first gameplay room. Main ran about
8 minutes; the first candidate ran about 9 minutes and completed its capture at world+1000.
The candidate's picture showed the character, door, lights and room surfaces where main
showed mostly dark speckles and corrupted geometry. A second candidate run reused its
native cache, reset the save and ran about 8 minutes. Scripted left-stick input moved and
turned the character away from the doorway into the room; right-stick input rotated the
camera. Success here means observed input-responsive gameplay, not merely a loading screen
or a frame-count threshold. The second run was stopped deliberately after this check.

The private per-present summaries for world-relative frames 600 through 780 in the first
room reported the following. These are descriptive diagnostics, not evidence of a speedup:
native compilation was still pending, and the candidate had debugger instrumentation during
part of its run. The repeat tested movement through different views, not matched timing.

| Measurement | Main | Candidate |
|---|---:|---:|
| Present intervals | 181 | 181 |
| Elapsed time for those intervals | 50.730 s | 49.433 s |
| Present rate | 3.57 fps | 3.66 fps |
| Median present interval | 273 ms | 272 ms |
| 99th percentile present interval | 673 ms | 462 ms |

None of the three runs grew a crash report or reported device loss. Main was stopped by
the test harness after an incomplete native GPU wait reached 1,576 ms; that guard is not
proof of device loss. Neither candidate run hit that guard. Host display power settings
and focus were unchanged, and the owned test processes and silent audio sinks were removed.

Seven pipelines remained pending on both versions, with roughly 500 ms of pipeline waiting
per recorded title frame. Their cause is unresolved; the fix does not solve those stalls.
The room still has dark/missing surfaces and other artifacts. It is visibly better and
controllable, but not console-correct or smooth. P-9 remains open; no steady 30 fps claim.

Authored shader tests: 227 passed, 2 ignored. Windows CI passed workspace tests and both
strict Clippy modes at `be59321`; the asset-policy check also passed. Only documentation
and profile measurement text changed after the tested implementation.
