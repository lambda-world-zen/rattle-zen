#!/bin/bash
# Checks the type-class compiler: every refused program is refused with its written message, and every example
# compiles to native code and prints exactly its .out file.
#   lang/compiler/hkt/check.sh
set -uo pipefail
cd "$(dirname "$0")/../../.."
rzc=lang/compiler/hkt/rzc.py std=lang/std/typeclass bad=0
for f in "$std"/refused/*.rz; do
  want=$(head -1 "$f" | sed 's/^-- expect: //')
  got=$(python3 "$rzc" check "$f" 2>&1)
  if [[ $got == refused:* && $got == *"$want"* ]]; then echo "refused  $(basename "$f" .rz)"
  else echo "FAIL     $(basename "$f" .rz): wanted \"$want\", got \"$got\""; bad=1; fi
done
for f in "$std"/examples/*.rz; do
  if diff <(python3 "$rzc" run "$f" 2>/dev/null) "${f%.rz}.out" > /dev/null; then echo "ran      $(basename "$f" .rz), output exact"
  else echo "FAIL     $(basename "$f" .rz): output differs from ${f%.rz}.out"; bad=1; fi
done
[ $bad = 0 ] && echo "all checks passed" || { echo "some checks failed"; exit 1; }
