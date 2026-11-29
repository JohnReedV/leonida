# R-2: guard buffer reads before accessing the resource

An EXEC-masked buffer instruction currently reads the resource in every host lane and selects
which destination registers to update afterward. A lane outside EXEC need not have a valid
buffer descriptor. Selecting its old register after the read does not suppress that access.

`LEONIDA_BUFFER_LOAD_GUARDS=1` branches around ordinary dword and typed buffer reads and joins
their components before applying the existing destination-register mask. Descriptor-index
calculation stays before the branch, so it cannot put wave or group synchronization inside
per-lane control flow. Byte/short, explicit-format and constant-buffer special cases are
unchanged. The switch is off by default and included in the shader-cache key.

## Validation

On commit `cf7d9fe`, the authored structural regression covers twelve buffer-load variants.
The authored D3D12 readback test passes under Proton 11.0 on an RTX 5090 with NVIDIA
580.173.02: active lanes receive the buffer value and inactive lanes retain their sentinel.
Both Windows CI checks pass, including workspace tests and Clippy. The asset-policy check
passes. These establish the emitted control flow and register behavior, not a gameplay fix.

In a private offline compute-shader conversion check, the disabled option produces identical
DXIL for all 1,053 inputs. With the option enabled, 430 outputs change; all 430 pass DXIL
validation and all 1,053 convert with the tested vkd3d compiler. No inputs or derived outputs
are included here.

The exact PR executable was tested offline on Pop!_OS 22.04, Proton 11.0, Core i9-14900KS,
64 GB RAM, RTX 5090 and NVIDIA 580.173.02, using the Series X configuration and a
3840 x 2160 swapchain. The run used vkd3d-proton `71cae091b06571e51446cf2a937f0b04c237c04d`
with the separately tested custom-heap repair and passive fence observation, with descriptor
QA disabled. It advanced past the earlier 1.5-second test threshold, but the controller
stopped a later incomplete native GPU wait after 10.16 seconds, before verified player control.
This does not establish a permanent GPU hang. It is not a gameplay pass.

A private differential run disabled only vkd3d's optimized descriptor-copy vtable while
keeping shader diagnostics off. It also reached the 3D transition and stopped on an incomplete
native GPU wait above ten seconds. Generic descriptor copying did not resolve the blocker.
An earlier diagnostic run with descriptor QA enabled reached input-responsive first-room
play, but QA changes shader execution and still reported image descriptor faults; it cannot
substitute for normal-runtime validation. One further discarded run selected an older runtime
through its case name and is excluded from conclusions about the current runtime.

R-2 remains unresolved. No frame-rate or rendering improvement is claimed, and the option
remains off by default. The PR must remain unready until normal-runtime gameplay and a
relevant before/after comparison confirm the benefit.
