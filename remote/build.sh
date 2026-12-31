#!/bin/bash
# Builds the native Remote peer: bash gaucho/remote/build.sh STAGE_ONE LIBRARY OUT
# STAGE_ONE is the Gaucho-written compiler, LIBRARY a folder with prelude, concurrent, host, integers and text .gh.
# Its job folder holds gaucho/remote, gaucho/std and the compiler's syntax (its List) with peer.gh at the root; the compiler's signed driver builds it.
# Run it as: OUT --input --listen PORT (receiver) or OUT --input --connect 127.0.0.1:PORT (caller); see peer.gh.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); gaucho=$(cd "$here/.." && pwd)
one=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); library=$(cd "$2" && pwd); out=$3; [[ $out == /* ]] || out=$PWD/$out
work=$(mktemp -d "${TMPDIR:-/tmp}/gaucho-peer.XXXXXX"); trap 'rm -rf "$work"' EXIT
mkdir "$work/in"; cp -R "$gaucho/remote" "$gaucho/std" "$gaucho/compiler/syntax" "$work/in/"; cp "$here/peer.gh" "$work/in/peer.gh"
cp -R "$library" "$work/in/library"; echo "object peer.gh" > "$work/in/job"
bash "$gaucho/compiler/macho/build.sh" "$one" "$work/in" "$out" > "$work/build.log" 2>&1 || { tail -c 3000 "$work/build.log" >&2; exit 1; }
