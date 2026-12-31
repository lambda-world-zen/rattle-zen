#!/usr/bin/env bash
# Runs every case here through Gaucho's capture pass, built with rustc from the compiler's own sources,
# and compares each with its first line: accept, or the exact refusal words. Exit 0 only when all match.
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d "${TMPDIR:-/tmp}/capture.XXXXXX")
trap 'rm -rf "$work"' EXIT
rustc --edition 2021 -O main.rs -o "$work/capture" 2>"$work/rustc" || { cat "$work/rustc"; exit 2; }
pass=0 fail=0
for f in *.rz; do
  want=$(sed -n '1s/^-- expect: //p' "$f")
  got=$("$work/capture" "$f" | cut -f2)
  if [[ $want == accept && $got == ok ]] || [[ $want != accept && $got == "refused: "*" $want" ]]; then
    echo "ok    ${f%.rz}: ${got}"; pass=$((pass+1))
  else
    echo "FAIL  ${f%.rz}: want ${want}, got ${got}"; fail=$((fail+1))
  fi
done
echo "$pass of $((pass+fail)) as expected"
[[ $fail == 0 ]]
