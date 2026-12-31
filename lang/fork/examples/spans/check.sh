#!/usr/bin/env bash
# Refusals placed in bytes: lang/fork/examples/spans/check.sh [MAC_KIT]. Defaults to rustc; with the installed
# Mac kit directory the same program is built by Rattle. Runs from the repository root.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd)
work=$(mktemp -d "${ZEN_SCRATCH:-$PWD}/spans.XXXXXX")
trap 'rm -rf "$work"' EXIT
export PATH="$HOME/.cargo/bin:$PATH"
cp "$root"/lang/fork/gaucho/src/syntax.rs "$root"/lang/fork/gaucho/src/check.rs "$root"/lang/fork/gaucho/src/matrix.rs "$work/"
if [ "$#" -eq 0 ]; then
    cp "$here/main.rs" "$work/main.rs"
    rustc --edition 2021 -O "$work/main.rs" -o "$work/app"
else
    cp -R "$1" "$work/kit"
    cp "$here/main.rs" "$work/main.rt"
    "$work/kit/rattle-mac" --app "$work/main.rt" -o "$work/app"
fi
cd "$root" && "$work/app"
