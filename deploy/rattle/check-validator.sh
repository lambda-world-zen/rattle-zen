#!/bin/bash
# check-validator.sh VALIDATOR SOURCE    A validator must accept a true proof and refuse a false one.
# SOURCE is the antt folder of anthropics/rattle, with its symbolic links followed. It is not changed.
set -euo pipefail
antt=$(realpath "$1"); src=$(realpath "$2"); t=$(mktemp -d); trap 'rm -rf -- "$t"' EXIT
mkdir -p "$t/bench"; cp -RL "$src/lib" "$t/lib"; cp -RL "$src/bench/natural" "$t/bench/natural"; cd "$t/bench/natural"
f=src/Natural/List.antt
say() { "$antt" check --no-cache $f 2>&1 | tail -n 1 || true; }
right=$(say); echo "as written: $right"
# Reversing a list now drops its items, so the lemmas about it no longer hold.
sed 's/^rev (x ∷ xs) = rev xs ++ (x ∷ \[\])$/rev (x ∷ xs) = rev xs/' $f > changed; ! cmp -s changed $f; mv changed $f
wrong=$(say); echo "one line changed: $wrong"
[[ $right == *"25 declaration(s) admitted, 0 rejected"* && $wrong == *"19 declaration(s) admitted, 6 rejected"* ]] && echo pass
