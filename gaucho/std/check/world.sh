#!/bin/bash
set -euo pipefail
root=$(cd "$(dirname "$0")/../../.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/world.XXXXXX")
trap 'rm -rf "$work"' EXIT
src=$work/src
mkdir -p "$src"/{syntax,editor,std} "$work"/{original,actual}
cp "$root"/gaucho/compiler/syntax/{chars,tree,spans,token}.gh "$src/syntax/"
cp "$root"/gaucho/std/{fold,list,world}.gh "$src/std/"
cp "$root/gaucho/editor/json.gh" "$src/editor/"
cp -R "$root/lang-bench/score/parts" "$src/"
cp "$root/gaucho/std/check/world.gh" "$src/main.gh"
score=$root/lang-bench/score
# Expose the recorder's definitions in this temporary module. Keep its entry
# point in the reference executable, built directly from the original source.
cp "$score/record.gh" "$src/record.gh"
"$1" build "$src/record.gh" -o "$work/reference"
{ echo 'export (Answer(..), names, making, readAll)'; sed '/^main :/,$d' "$score/record.gh"; } > "$src/record.gh"
"$1" build "$src/main.gh" -o "$work/check"
node "$score/check/answers.mjs" make "$work/cases"
input="$work/cases/001 the saved record/in"
"$work/reference" "$input" "$work/original" > "$work/ref"
grep -qx recorded "$work/ref"
"$work/check" "$input" "$work/actual" > "$work/result"
printf 'recorded\nstopped: no answer in the file refusals\nelapsed 7\n' | diff - "$work/result"
cmp "$work/original/evidence.json" "$work/actual/evidence.json"
cat "$work/result"
