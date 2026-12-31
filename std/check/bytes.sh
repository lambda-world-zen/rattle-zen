#!/bin/bash
# The laws of the library's bytes on made-up values, and that a wrong law is found: bash gaucho/std/check/bytes.sh GAUCHO
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd -P); work=$(mktemp -d "${TMPDIR:-/tmp}/bytes.XXXXXX"); trap 'rm -rf "$work"' EXIT
cat > "$work/want" <<'WANT'
as many bytes as numbers: held on 200
both joined, cut where they met: held on 200
none is empty: held on 200
lowest first: held on 200
highest first: held on 200
a digit and back: held on 200
0 0 0 <>
wrong: no byte is past 200: BROKEN by 201 , made from 7
WANT
mkdir "$work/std"; cp "$here"/../{fold,list,bytes,tries}.gh "$work/std/"; cp "$here/bytes.gh" "$work/main.gh"; "$1" build "$work/main.gh" -o "$work/bytes"
"$work/bytes" > "$work/out"; if diff "$work/want" "$work/out"; then echo "all as expected"; else echo "WRONG another output"; exit 1; fi
