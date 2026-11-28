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

Validation is in progress on RTX 5090, NVIDIA 580.173.02, i9-14900KS, 64 GB RAM,
Pop!_OS 22.04, Proton 11.0. Current-main comparison base: `e57a26a`.
No gameplay or frame-rate improvement is claimed until the paired runs complete.
P-9 remains open; this change does not establish steady 30 fps.
