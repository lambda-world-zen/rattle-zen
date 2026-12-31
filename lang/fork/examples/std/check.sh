#!/usr/bin/env bash
# lang/fork/examples/std/check.sh: the standard library native Gaucho supplies (fixed-width numbers, bytes and
# UTF-8 text, arrays, maps and sets), through lang/gaucho as any program uses it. Apple silicon Mac only.
#   runs      limits.gh prints limits.out exactly: overflow, a zero divisor, a shift too far, a number out of
#             range, bytes that are not UTF-8 and a slice inside a character each come back as a handled answer.
#             tools/gaucho-std-wired's numbers.gh, text.gh and collections.gh print their .out files exactly.
#   refused   each refused/*.gh is checked or refused as its "-- expect:" line says ("refused: WORDS" when the
#             refusal must say WORDS): wrong widths, wrong element types, ignored failures, unknown primitives.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../../.." && pwd)
[[ $(uname -sm) == "Darwin arm64" ]] || { echo "needs an Apple silicon Mac"; exit 2; }
work=$(mktemp -d "${TMPDIR:-/tmp}/std-examples.XXXXXX"); trap 'rm -rf "$work"' EXIT
gaucho=$root/lang/gaucho
fail=0
run() { # NAME GH OUT
  if ! bash "$gaucho" run "$2" > "$work/$1.got" 2> "$work/$1.err"; then
    echo "$1: did not run: $(head -c 300 "$work/$1.err")"; fail=1
  elif cmp -s "$3" "$work/$1.got"; then echo "$1: ran exact, $(wc -l < "$3" | tr -d ' ') lines"
  else echo "$1: differs:"; diff "$3" "$work/$1.got" | head -6; fail=1; fi
}
bash "$gaucho" check "$here/limits.gh" > /dev/null 2>&1   # the first use builds native Gaucho
run limits "$here/limits.gh" "$here/limits.out"
for a in numbers text collections; do run "$a" "$root/tools/gaucho-std-wired/$a.gh" "$root/tools/gaucho-std-wired/$a.out"; done
for f in "$here"/refused/*.gh; do
  n=$(basename "$f" .gh)
  want=$(sed -n '1s/^-- expect: //p' "$f")
  said=$(bash "$gaucho" check "$f" 2>&1); code=$?
  case $want in
    checked) [[ $code == 0 ]] && echo "$n: checked" || { echo "$n: REFUSED: $(echo "$said" | head -1)"; fail=1; } ;;
    refused:*) words=${want#refused: }
      if [[ $code != 0 && $said == *"$words"* ]]; then echo "$n: refused ($words)"
      else echo "$n: WRONG (wanted refused: $words): $(echo "$said" | head -1)"; fail=1; fi ;;
    *) echo "$n: no expect line"; fail=1 ;;
  esac
done
[[ $fail == 0 ]] && echo "all as expected"
exit $fail
