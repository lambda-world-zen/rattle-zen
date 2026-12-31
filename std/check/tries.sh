#!/bin/bash
# The laws of the list library on made-up values, and that a wrong law is found: bash gaucho/std/check/tries.sh GAUCHO
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd -P); work=$(mktemp -d "${TMPDIR:-/tmp}/tries.XXXXXX"); trap 'rm -rf "$work"' EXIT
cat > "$work/want" <<'WANT'
append groups as it likes: held on 200
empty changes nothing: held on 200
length is a fold: held on 200
length of both is the sum: held on 200
find is the first that fits: held on 200
foldr with Cons gives the list back: held on 200
map keeps composition: held on 200
reversed turns both and changes their places: held on 200
onto is reversed, then append: held on 200
foldMap is concat of map: held on 200
sorted is in order: held on 200
sorted keeps what there is: held on 200
takeWhile takes only what fits: held on 200
split and between undo each other: held on 200
lines hold no new line: held on 200
an option holds at most one: held on 200
wrong: every sum is below 5000: BROKEN by [5000], made from 1
wrong: append does not care which comes first: BROKEN by [0] and [1], made from 2
wrong: no text has a new line after a letter: BROKEN by <a\n>, made from 386168
WANT
mkdir "$work/std"; cp "$here"/../{fold,list,tries}.gh "$work/std/"; cp "$here/tries.gh" "$work/main.gh"; "$1" build "$work/main.gh" -o "$work/tries"
"$work/tries" > "$work/out"; if diff "$work/want" "$work/out"; then echo "all as expected"; else echo "WRONG another output"; exit 1; fi
