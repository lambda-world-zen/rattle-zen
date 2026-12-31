#!/bin/bash
# Shared class ancestors checked without the exponential closure, and the error type fixed by the constraint written
# last. make.gh (Gaucho) writes the programs; the gaucho command checks each. On a Mac: bash check.sh
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); gaucho=$here/../../../gaucho
work=$(mktemp -d "${TMPDIR:-/tmp}/diamond.XXXXXX"); trap 'rm -rf "$work"' EXIT; mkdir "$work/in" "$work/out"
"$gaucho" run "$here/make.gh" --files "$work/in" "$work/out" || { echo "FAIL make.gh did not run"; exit 1; }
bad=0
verdict() { # FILE WANT(ok|refused) WHY
  local got=refused; ( cd "$work/out" && /usr/bin/perl -e 'alarm 20; exec @ARGV' "$gaucho" check "$1" ) > "$work/said" 2>&1 && got=ok
  if [[ $got == "$2" ]]; then echo "ok    $3"; else echo "WRONG $3: $got, wanted $2: $(head -c 300 "$work/said")"; bad=1; fi
}
verdict diamond-2.gh ok '2 diamonds on two parameters pass'
verdict diamond-30.gh ok '30 diamonds on two parameters pass within 20 s'
verdict last-nat.gh ok 'the constraint written last (Nat) fixes the error type: raise of a Nat passes'
verdict last-text.gh refused 'written last as Text: raise of a Nat is refused, though the first constraint would fit'
[[ $bad == 0 ]] && echo 'all as expected'
exit $bad
