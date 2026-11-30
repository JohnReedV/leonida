# Native Proton runtime corrections

These are source patches, not game data or replacement DLL downloads. They apply to
[vkd3d-proton](https://github.com/HansKristian-Work/vkd3d-proton) commit
`71cae091b06571e51446cf2a937f0b04c237c04d` and its
[dxil-spirv](https://github.com/HansKristian-Work/dxil-spirv) submodule at
`b540c8a2484eecc7c2155994c806bbd8a8706f41`. Keep the upstream licenses with any
runtime package you build. These patches do not change shader arithmetic or skip work.

The updated compiler removes the legacy structurizer responsible for the observed
pipeline-worker stack overflows. `dxil-spirv-handles.txt` also runs the compiler's
existing resource-handle sinking analysis without descriptor QA. DXIL can create a
handle before the branch that accesses its resource. Materializing its Vulkan
descriptor in that earlier block can access a descriptor on an inactive path.
The patch defers the handle to the blocks that actually use it. The compiler's
existing conservative-use rules remain in force.

`vkd3d-custom-heaps.txt` retains the allocator correction used by the tested
runtime: CUSTOM heaps with unrestricted buffer usage must not reuse UPLOAD or
READBACK chunks whose implicit usage flags are restricted. Normalized memory
properties alone do not establish compatible buffer usage. The passive fence
observer used for validation is not part of these patches.

`vkd3d-shader-revision.txt` invalidates shaders compiled before handle sinking was
enabled. Applying a source patch does not change the pinned upstream Git revision.
Without this compiler-revision change, the runtime accepts older pipeline-cache
entries: they can reuse the old shader, or repeatedly miss the driver's cache and
recompile without replacing the old identifier. Keep this patch with the handle
patch; users should not have to delete their caches by hand.

Use an external checkout at the revisions above, with its submodules populated.
Apply the patches from that checkout, replacing the absolute Leonida path:

```sh
patch --dry-run -p1 < /path/to/leonida/native-runtime/vkd3d-custom-heaps.txt
patch -p1 < /path/to/leonida/native-runtime/vkd3d-custom-heaps.txt
patch --dry-run -p1 < /path/to/leonida/native-runtime/vkd3d-shader-revision.txt
patch -p1 < /path/to/leonida/native-runtime/vkd3d-shader-revision.txt
patch --dry-run -d subprojects/dxil-spirv -p1 \
  < /path/to/leonida/native-runtime/dxil-spirv-handles.txt
patch -d subprojects/dxil-spirv -p1 \
  < /path/to/leonida/native-runtime/dxil-spirv-handles.txt
```

Build the x64 runtime using upstream's build instructions, with descriptor QA
disabled. Keep build output outside Leonida. Pass the folder containing the
matching `d3d12.dll` and `d3d12core.dll` to `scripts/run-gta6-linux.sh --vkd3d-dir`.
Do not replace Steam's shared Proton installation. A Leonida profile cannot update
the native compiler or apply these patches.

## Authored structural regression

`guarded-handle.hlsl` contains only an authored texture access and output store.
Compile it with DXC `-T cs_6_6 -E main -Od`, placing the DXIL outside this repository.
The unoptimized input deliberately retains early handle creation. Convert it with
dxil-spirv's `--bindless` option, validate with `spirv-val --target-env vulkan1.3`,
then disassemble with `spirv-dis`, keeping every output outside the repository.
Run `bash native-runtime/check-handle-guard.sh /path/to/guarded-handle.spvasm`.
The check fails on the pinned compiler before the patch and passes afterward;
both outputs pass SPIR-V validation. Optimized DXC input already places this
simple fixture's handle inside the branch and is not the regression case.

For hardware, corpus and gameplay measurements and their limits, see
[the startup validation note](../docs/notes/2026-11-29-proton-compiler-stacks.md).
