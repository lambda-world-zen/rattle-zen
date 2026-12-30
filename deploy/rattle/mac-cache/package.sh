#!/bin/bash
# Run in a clean directory containing the unpacked compiler kit.
set -euo pipefail
export LC_ALL=C COPYFILE_DISABLE=1
here=$(cd "$(dirname "$0")" && pwd -P)
kit=rattle-aarch64-macos
mkdir mac-stdlib
cp "$here/rattle-mac" "$here/../../.."/research/rattle-core/{mac-cache.py,policy.rt} "$here/check.sh" "$kit"/{CHANGES,LICENSE,NOTICE,NOTICE-rattle} mac-stdlib/
export RATTLE_KIT=$PWD/$kit RATTLE_CACHE=$PWD/mac-stdlib/cache
mkdir "$RATTLE_CACHE"
mac-stdlib/rattle-mac >/dev/null
mac-stdlib/rattle-mac -O3 >/dev/null
[[ $(find mac-stdlib/cache/rattle-mac -name '*.rti' | wc -l) -eq 14 ]]
if grep -aEl '/(Users|Volumes|private/var|home|srv)/' mac-stdlib/cache/rattle-mac/*/*; then exit 1; fi
tar czf mac-stdlib.tar.gz mac-stdlib
shasum -a 256 mac-stdlib.tar.gz
