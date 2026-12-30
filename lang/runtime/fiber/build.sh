#!/bin/bash
# build.sh OUT [x86|mac]   one crate: fiber.rt then main.rt, optimised, no unsafe anywhere.
# x86 uses the official Linux kit (KIT, STD); mac uses Rattle Zen's mac-v2 kit (RZ_HOME), as ./lang/rz does.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); out=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); target=${2:-x86}
! grep -n '\bunsafe\b' "$here"/fiber.rt "$here"/main.rt | grep -v '//' || { echo "unsafe found"; exit 1; }
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
if [[ $target = mac ]]; then
  kit=${RZ_HOME:-$HOME/Library/Caches/rattle-zen/mac-v2}
  # The same header as ./lang/rz emits; rattle-mac passes --target aarch64-macos itself.
  { echo "#![dialect(Rust)]"; echo "#![targets(\"x86_64-linux\")]"; cat "$here/fiber.rt" "$here/main.rt"; } > "$work/main.rt"
  "$kit/rattle-mac" --app "$work/main.rt" -o "$out" -O3 >&2
else
  kit=$(realpath "${KIT:-$RATTLE_X86_KIT}") std=$(realpath "${STD:?set STD to the x86 standard library interfaces}")
  { echo '#![dialect(Rust)]'; echo '#![targets("x86_64-linux")]'; cat "$here/fiber.rt" "$here/main.rt"; } > "$work/main.rt"
  crates=(); for c in core os access global alloc heap std; do crates+=("$c=$std/$c.rti"); done
  TMPDIR=$work "$kit/rattle" build --unproved -O3 --crate-name fibers --output "$out" --library-crates core,os,access,global,alloc,heap,std \
    "${crates[@]}" "fibers=$work/main.rt,core,std"
fi
