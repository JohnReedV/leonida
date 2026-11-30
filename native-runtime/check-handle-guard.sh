#!/usr/bin/env bash
# Check spirv-dis output from guarded-handle.hlsl compiled with DXC -Od.
set -euo pipefail
if (($# != 1)); then
    printf 'Usage: %s guarded-handle.spvasm\n' "$0" >&2
    exit 2
fi
awk '
    $3 == "OpLabel" { block = $1 }
    $3 == "OpLoad" { loaded_in[$1] = block }
    $1 == "OpBranchConditional" { guarded[$3] = 1 }
    $3 == "OpImageFetch" {
        accesses++
        if (!guarded[block] || loaded_in[$5] != block) bad++
    }
    END {
        if (accesses != 1 || bad) {
            print "FAIL: the texture descriptor was loaded outside its access block"
            exit 1
        }
        print "PASS: the texture descriptor is loaded inside its guarded access block"
    }
' "$1"
