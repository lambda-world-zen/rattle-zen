#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
driver=../../../gaucho
"$driver" run local-poly.rz | diff -u local-poly.out -
if got=$("$driver" check local-mono.rz 2>&1); then exit 1; fi
[[ $got == *"local-mono.rz:5: argument: expected Nat, found Text"* ]] || { echo "$got" >&2; exit 1; }
echo 'Polymorphic output exact, captured local refused at its second use'
