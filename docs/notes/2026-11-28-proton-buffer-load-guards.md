# R-2: guard buffer reads before accessing the resource

An EXEC-masked buffer instruction currently reads the resource in every host lane and selects
which destination registers to update afterward. A lane outside EXEC need not have a valid
buffer descriptor. Selecting its old register after the read does not suppress that access.

`LEONIDA_BUFFER_LOAD_GUARDS=1` branches around ordinary dword and typed buffer reads and joins
their components before applying the existing destination-register mask. Descriptor-index
calculation stays before the branch, so it cannot put wave or group synchronization inside
per-lane control flow. Byte/short, explicit-format and constant-buffer special cases are
unchanged. The switch is off by default and included in the shader-cache key.

Validation is in progress. The authored regression checks the emitted access branch and its
phi predecessors. A GPU fixture checks that inactive lanes retain their destination registers.
Gameplay results and hardware details will be recorded before this PR is made ready.
