#!/usr/bin/env bash
# Default to rustc. Pass the installed Mac kit directory to exercise Rattle.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d "${ZEN_SCRATCH:-$PWD}/classes.XXXXXX")
trap 'rm -rf "$work"' EXIT
cp "$here"/../../gaucho/src/{infer,instances,classes}.rs "$work/"
if [ "$#" -eq 0 ]; then
    cp "$here/demo.rs" "$work/main.rs"
    rustc --edition 2021 -Dwarnings "$work/main.rs" -o "$work/app"
else
    cp -R "$1" "$work/kit"
    cp "$here/demo.rs" "$work/main.rt"
    "$work/kit/rattle-mac" --app "$work/main.rt" -o "$work/app"
fi
"$work/app"
