#!/bin/bash
# lang/remote/protocol/check/check.sh: the Remote protocol against an
# independent encoder, then every refusal. Needs rustc and python3.
set -eu
export PATH="$HOME/.cargo/bin:$PATH"
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
python3 -I "$here/encode.py" "$work/stream.bin" "$work/sizes.txt"
rustc --edition=2021 -O --crate-type=lib --crate-name gaucho_remote "$here/../src/lib.rs" -o "$work/libgaucho_remote.rlib"
rustc --edition=2021 -O "$here/check.rs" --extern gaucho_remote="$work/libgaucho_remote.rlib" -o "$work/check"
cd "$work" && ./check
