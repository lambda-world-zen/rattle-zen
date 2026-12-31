#!/bin/bash
# Build gaucho-remote (or, with MAIN, another driver of the same crate) with rustc from the compiler's
# own modules and the Remote wire protocol. Usage: bash remote/build.sh OUT [MAIN.rs]
set -euo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
here=$(cd "$(dirname "$0")" && pwd)
lang=$(cd "$here/../../../.." && pwd)
out=$1
main=${2:-$here/main.rs}
work=$(mktemp -d "${ZEN_SCRATCH:-${TMPDIR:-/tmp}}/gaucho-remote.XXXXXX")
trap 'rm -rf "$work"' EXIT
rustc --edition=2021 -O --crate-type=lib --crate-name protocol "$lang/remote/protocol/src/lib.rs" -o "$work/libprotocol.rlib"
rustc --edition=2021 -O --crate-type=lib --crate-name grants "$lang/remote/grants/src/lib.rs" --extern protocol="$work/libprotocol.rlib" -o "$work/libgrants.rlib"
rustc --edition=2021 -O --crate-type=lib --crate-name ledger "$lang/remote/ledger/src/lib.rs" --extern protocol="$work/libprotocol.rlib" -o "$work/libledger.rlib"
cp -R "$here/.." "$work/crate"
# lower.rs embeds the runtime, and include_str! reads only inside the crate.
mkdir -p "$work/crate/runtime"
cp "$lang/runtime/fiber/"{fiber,io}.rt "$lang/runtime/host/"{host,glue}.rt "$work/crate/runtime/"
# The standard runtime is moving under lang; until then it is beside it.
std=$lang/std/runtime/std.rt
[ -f "$std" ] || std=$lang/../tools/gaucho-std-runtime/std.rt
cp "$std" "$work/crate/runtime/"
mkdir -p "$work/crate/library"
cp "$lang/std/typeclass/"{prelude,concurrent}.rz "$work/crate/library/"
cp "$lang/std/integers/integers.gh" "$lang/std/text/text.gh" "$work/crate/library/"
cp "$main" "$work/crate/main.rs"
# A driver of its own may keep a module, fibers.rs, beside it.
if [ -f "$(dirname "$main")/fibers.rs" ]; then cp "$(dirname "$main")/fibers.rs" "$work/crate/"; fi
rustc --edition=2021 -O "$work/crate/main.rs" --extern protocol="$work/libprotocol.rlib" --extern grants="$work/libgrants.rlib" --extern ledger="$work/libledger.rlib" -o "$out"
