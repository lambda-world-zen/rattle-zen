#!/bin/bash
# Run the compiler's original acceptance and refusal corpora through Gaucho, each file copied as .gh: the command takes no other name.
set -euo pipefail
lang=$(cd "$(dirname "$0")/.." && pwd)
dir=${1:?supply a corpus directory}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for f in "$dir"/refused/*.rz; do
  want=$(sed -n '1s/^-- expect: //p' "$f")
  [[ -n $want ]]
  cp "$f" "$tmp/program.gh"
  if "$lang/gaucho" check "$tmp/program.gh" >"$tmp/out" 2>"$tmp/err" || [[ -s $tmp/out ]] || ! grep -Fq -- "$want" "$tmp/err"; then
    echo "$f should be refused with $want" >&2
    cat "$tmp/err" >&2
    exit 1
  fi
  echo "refused ${f##*/}"
done
for f in "$dir"/examples/*.rz; do
  cp "$f" "$tmp/program.gh"
  "$lang/gaucho" run "$tmp/program.gh" >"$tmp/out"
  diff -u "${f%.rz}.out" "$tmp/out"
  echo "exact ${f##*/}"
done
