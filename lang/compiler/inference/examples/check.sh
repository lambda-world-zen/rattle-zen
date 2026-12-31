#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
driver=$(cd ../../.. && pwd)/gaucho
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
# The command takes a source named .gh.
for name in local-poly local-mono; do cp "$name.rz" "$tmp/$name.gh"; done
"$driver" run "$tmp/local-poly.gh" | diff -u local-poly.out -
if got=$("$driver" check "$tmp/local-mono.gh" 2>&1); then exit 1; fi
[[ $got == *"local-mono.gh:5: argument: expected Nat, found Text"* ]] || { echo "$got" >&2; exit 1; }
echo 'Polymorphic output exact, captured local refused at its second use'
