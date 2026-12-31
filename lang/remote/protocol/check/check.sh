#!/bin/bash
# lang/remote/protocol/check/check.sh: the Remote protocol against an independent encoder, written in Gaucho
# (encode.gh), then every refusal. On an Apple silicon Mac with rustc; GAUCHO names another gaucho command.
set -euo pipefail
export PATH="$PATH:$HOME/.cargo/bin" LC_ALL=C
here=$(cd "$(dirname "$0")" && pwd)
gaucho=${GAUCHO:-$here/../../../gaucho}
work=$(mktemp -d "${TMPDIR:-/tmp}/remote-protocol.XXXXXX")
trap 'rm -rf "$work"' EXIT
# The fingerprints encode.gh writes out, beside what the Mac's own shasum says.
while read -r name words; do
  sum=$(printf %s "$words" | shasum -a 256 | cut -c1-64)
  grep -qx "$name = \"$sum\"" "$here/encode.gh" || { echo "FAIL encode.gh: $name is not the fingerprint of '$words'"; exit 1; }
done <<'WORDS'
root root
sig sig
obj obj
increment inc x = x + 1
dependency dependency
WORDS
"$gaucho" run "$here/encode.gh" > "$work/said"
sed -n 1p "$work/said" | xxd -r -p > "$work/stream.bin"
sed -n 2p "$work/said" > "$work/sizes.txt"
rustc --edition=2021 -O --crate-type=lib --crate-name gaucho_remote "$here/../src/lib.rs" -o "$work/libgaucho_remote.rlib"
rustc --edition=2021 -O "$here/check.rs" --extern gaucho_remote="$work/libgaucho_remote.rlib" -o "$work/check"
cd "$work" && ./check
