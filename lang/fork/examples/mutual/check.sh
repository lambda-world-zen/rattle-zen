#!/bin/bash
# Functions that call each other last, on an Apple silicon Mac: millions of calls in a small stack, exact output.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); lang=$here/../../..; bad=0
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
for p in classes io; do
  "$lang/gaucho" build "$here/$p.gh" -o "$work/$p" >"$work/log" 2>&1 || { tail -5 "$work/log"; echo "$p does not build"; bad=1; continue; }
  (ulimit -s 512; "$work/$p") >"$work/out"; code=$?
  [[ $code = 0 ]] && diff -u "$here/$p.out" "$work/out" && echo "$p exact in 512 KiB of stack" || { echo "$p stopped with $code"; bad=1; }
done
exit $bad
