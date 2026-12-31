#!/bin/bash
# Maps, sets and arrays on made-up runs of puts and cuts, beside a plain list: bash gaucho/std/check/holders.sh GAUCHO
# Over the library's modules, over the ones built into the compiler, and over four spoiled copies of the library, each
# of which must be noticed.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd -P); work=$(mktemp -d "${TMPDIR:-/tmp}/holders.XXXXXX"); trap 'rm -rf "$work"' EXIT; gaucho=$1; bad=0
lay() { mkdir -p "$work/$1/std"; cp "$here"/../{fold,list,tries,order,tree,slots,map,set,array}.gh "$work/$1/std/"; cp "$here/holders.gh" "$work/$1/main.gh"; }
tried() { "$gaucho" build "$work/$1/main.gh" -o "$work/$1/tried" > "$work/$1/said" 2>&1 || { echo "WRONG $1 does not build"; tail -5 "$work/$1/said"; return 1; }
  "$work/$1/tried" > "$work/$1/out" 2>&1 || { echo "WRONG $1 ended badly"; tail -3 "$work/$1/out"; return 1; }; }
spoil() { FROM=$3 TO=$4 perl -0pi -e 's/\Q$ENV{FROM}\E/$ENV{TO}/' "$work/$1/std/$2"; ! cmp -s "$here/../$2" "$work/$1/std/$2" || { echo "WRONG $1 was not spoiled"; exit 1; }; }
for x in library built-in union both part level; do lay $x; done
sed -i.whole '/-- library$/d' "$work/built-in/main.gh"
spoil union map.gh '| Equal -> Parts l True r' '| Equal -> Parts l True (joined Leaf (Entry j w) r)'
spoil both map.gh 'chosen (if here then wanted else (if wanted then False else True))' 'chosen wanted'
spoil part array.gh 'if to < from then None' 'if from == to then None'
spoil level map.gh 'balanced l (Entry j w) (placed r k v)' 'Node (h + 1) (n + 1) l (Entry j w) (placed r k v)'
for x in library built-in union both part level; do tried $x > "$work/$x/how" & done; wait
for x in library built-in; do
  cat "$work/$x/how"; [[ -s $work/$x/out ]] || { bad=1; continue; }
  laws=$(grep -c . "$work/$x/out"); held=$(grep -c ': held on 400$' "$work/$x/out" || true); grep -v ': held on 400$' "$work/$x/out" || true
  echo "$x: $held of $laws held on 400 made-up cases each"; [[ $held == "$laws" ]] || bad=1
done
for x in union both part level; do
  cat "$work/$x/how"; if grep -q ': BROKEN by ' "$work/$x/out" 2>/dev/null; then echo "noticed, $x spoiled: $(grep -m1 ': BROKEN by ' "$work/$x/out")"; else echo "WRONG $x spoiled is not noticed"; bad=1; fi
done
[[ $bad == 0 ]] && echo "all as expected"; exit $bad
