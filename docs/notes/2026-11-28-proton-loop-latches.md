# U-8: restore normalized loop back edges under Proton

The renderer replacement dropped the loop normalization from `e1bc755` and
`37cdd20`, originally upstream VIctory `364c1bc45c4510d0d07a1e58efaff8644165ded2`
and `91e3bdfd8f57b2917311583a99d676cc56b0c807`. Restore it before bitcode emission:
each loop header gets one back edge, each latch branches back to one header, and
empty-latch folding must preserve that property. Joining latches joins their phi
inputs; splitting an edge updates its phi predecessor. No shader work is omitted.

## Root cause and native compiler validation

The earlier first-room Proton runs retained seven pending pipelines and spent about
500 ms waiting for pipelines per recorded title frame. The game log also records
pipeline-worker stack overflows. In a CPU-only reproduction, the native DXIL-to-SPIR-V
converter recurses through `CFGNode::find_common_dominator` until its stack overflows.
The thread failure leaves its pipeline pending, so later frames keep waiting for it.

Re-emitting 1,053 privately captured compute inputs with the baseline produced
1,053 byte-identical matches to the actual translation cache. Seven outputs crashed
the native converter; all seven were used in the live run. With the restored loop
normalization, all 1,053 convert successfully. Twenty-two outputs changed, and all
22 pass SPIR-V validation for Vulkan 1.3, including the seven previously failing ones.
The converter came from the same vkd3d-proton `ec20719452e916baa2b9e69f33f18de4561a8313`
source as the local game DLLs. Inputs, output shaders, dumps and logs remain private.

The first live candidate removed the observed worker stack overflows, but its run
hit the unchanged 1,500 ms native-wait safety guard before the measurement window.
That is not a gameplay pass or proof of device loss. A repeat was stopped deliberately
while restoring a second related correction lost from `650f9dc`: a conditional with
two back edges must count the selected edge, abort at its existing limit and provide
complete counter/register phi predecessors. The current emitter's tail mapping is
preserved. No iteration limit is changed. Whether this caused that live wait is not
yet established; all 22 changed outputs from the first candidate passed DXIL validation.

Authored tests cover joining latch phi values, splitting a shared latch, equivalent
empty-latch spellings, both branch choices, self-loops, aliased destinations, finite
nested-loop results and pixel discard. The restored counter tests expose missing phi
inputs before the correction. The current structurer simplifies an aliased conditional
to a jump, so that test checks the executed iteration count instead of the number of
synthetic edge blocks. Shader tests pass: 234 passed, 2 ignored. The asset-policy check
passes. Windows CI at `8ae0823` passed workspace tests and both strict Clippy modes;
the follow-up at `0cd00ed` also passed the full Windows job.

## Gameplay validation

The second candidate restores both corrections. All 1,053 compute inputs convert,
all 22 changed outputs validate with both Microsoft DXIL validation and SPIR-V
validation, and four outputs differ from the first candidate. In the title, all
seven previously failing pipelines were created and no worker stack overflow was
observed. Both ordinary candidate runs nevertheless reached the unchanged native
GPU-wait guard before input-responsive gameplay. A serialized-list diagnostic
also stopped there. This remains unresolved; neither gameplay success nor a
frame-rate gain is claimed. The comparison includes the bounded code-table fix
from #137 on both sides; that fix has now merged into main.

A further conditional-loop abort experiment did not clear the live GPU wait and
is not included. Its separately warmed shader corpus passed DXIL and SPIR-V
validation, but that did not establish a gameplay benefit. Private serialized
command-list diagnostics narrowed one stop to an indirect compute dispatch whose
translated output is unchanged from the baseline and contains no loops or group
barriers. The argument and synchronization investigation is still in progress.
