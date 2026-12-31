#!/bin/bash
# Typed holes through the native command: rattle check and gaucho build on each cases/NAME.gh.
#   lang/fork/examples/holes/check.sh KIT [--print]
# KIT is the directory lang/fork/mac.sh built. rattle check prints the report of every hole at the first one;
# its output and "exit N" must equal cases/NAME.out byte for byte. Then gaucho build must refuse the same file
# and leave no program behind: a program with a hole is never lowered, built or cached.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
kit=$(cd "${1:?usage: check.sh KIT [--print]}" && pwd)
rattle=$kit/rattle-aarch64-macos/rattle
[ -x "$rattle" ] || { echo "no command at $rattle"; exit 2; }
tmp=$(mktemp -d "${ZEN_SCRATCH:-${TMPDIR:-/tmp}}/gaucho-holes.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
passed=0 failed=0
for program in "$here"/cases/*.gh; do
  name=$(basename "$program" .gh)
  got=$tmp/$name.got
  (cd "$here/cases" && "$rattle" check "$name.gh" >"$got" 2>&1; echo "exit $?" >>"$got")
  if [ "${2:-}" = --print ]; then
    echo "== $name"; cat "$got"; continue
  fi
  if cmp -s "$got" "$here/cases/$name.out"; then
    printf '%-10s check as expected\n' "$name"; passed=$((passed + 1))
  else
    printf '%-10s check DIFFERS\n' "$name"; failed=$((failed + 1))
    diff "$here/cases/$name.out" "$got" | sed 's/^/    /' | head -30
  fi
  out=$tmp/$name
  if (cd "$here/cases" && "$kit/gaucho" build "$name.gh" -o "$out" >"$tmp/$name.build" 2>&1); then
    printf '%-10s build ACCEPTED a program with a hole\n' "$name"; failed=$((failed + 1))
  elif [ -e "$out" ]; then
    printf '%-10s build refused but left a program\n' "$name"; failed=$((failed + 1))
  elif grep -q "hole.*to fill" "$tmp/$name.build"; then
    printf '%-10s build refused: %s\n' "$name" "$(grep -m1 "hole.*to fill" "$tmp/$name.build")"; passed=$((passed + 1))
  else
    printf '%-10s build refused for another reason:\n' "$name"; sed 's/^/    /' "$tmp/$name.build" | head -5; failed=$((failed + 1))
  fi
done
[ "${2:-}" = --print ] && exit 0
echo "$passed as expected, $failed differ"
[ "$failed" -eq 0 ]
