#!/usr/bin/env bash
# Build the same instance translator for the prelude and every negative control.
set -euo pipefail
repo=$(cd "$(dirname "$0")/../../../.." && pwd)
src=$repo/lang/fork/gaucho/src
generator=$repo/lang-bench/native-laws
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cp "$src"/{syntax,matrix}.rs "$generator/main.rs" "$stage/"
cat "$src/check.rs" "$generator/model.rs" >"$stage/check.rs"
out=${1:?output executable}
command -v rustc >/dev/null || export PATH="$HOME/.cargo/bin:$PATH"
if command -v rustc >/dev/null; then
  rustc --edition 2021 "$stage/main.rs" -o "$out"
  exit
fi
# The server, the only host with the x86 prover, has no rustc: build the same source as a Rust
# dialect crate with its x86 Rattle kit against the prebuilt standard library interfaces.
kit=${RATTLE_X86_KIT:-/mnt/data/zen-rattle/x86/rattle-x86_64-linux}
std=${RATTLE_X86_STD:-/mnt/data/zen-rattle/x86-std}
{ echo '#![dialect(Rust)]'; echo '#![targets("x86_64-linux")]'; cat "$stage/main.rs"; } >"$stage/main.rt"
crates=(); for c in core os access global alloc heap std; do crates+=("$c=$std/$c.rti"); done
TMPDIR=$stage "$kit/rattle" build --unproved -O3 --crate-name laws --output "$out" \
  --library-crates core,os,access,global,alloc,heap,std "${crates[@]}" "laws=$stage/main.rt,core,std" >&2
