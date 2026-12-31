#!/bin/bash
# Run the compiler's original acceptance and refusal corpora through Gaucho.
set -euo pipefail
lang=$(cd "$(dirname "$0")/.." && pwd)
dir=${1:?supply a corpus directory}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for f in "$dir"/refused/*.rz; do
  want=$(sed -n '1s/^-- expect: //p' "$f")
  [[ -n $want ]]
  if "$lang/gaucho" check "$f" >"$tmp/out" 2>"$tmp/err" || [[ -s $tmp/out ]] || ! grep -Fq -- "$want" "$tmp/err"; then
    echo "$f should be refused with $want" >&2
    cat "$tmp/err" >&2
    exit 1
  fi
  echo "refused ${f##*/}"
done
for f in "$dir"/examples/*.rz; do
  "$lang/gaucho" run "$f" >"$tmp/out"
  diff -u "${f%.rz}.out" "$tmp/out"
  echo "exact ${f##*/}"
done
