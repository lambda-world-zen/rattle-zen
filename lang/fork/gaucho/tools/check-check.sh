#!/bin/bash
# The Rust checker (gaucho/src/check.rs: pattern matrix, kinds, types, classes, instances, abilities) against the
# bootstrap (lang/compiler/patterns/matrix.py and lang/compiler/hkt/rzc.py): the same verdict, place and words for
# every pinned .rz program and for 20 broken copies of each that still parse more often than not.
# The one allowed difference: the bootstrap's matrix trusts constructors in patterns, so for an unknown one or a
# wrong number of fields it fails inside itself (or binds a field to the wrong value); there Rust must refuse, and
# each such case is listed.
#   lang/fork/gaucho/tools/check-check.sh RUSTC
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../../.." && pwd); rustc=${1:-rustc}
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
"$rustc" --edition 2021 -D warnings -O "$here/check_dump.rs" -o "$tmp/dump"
source "$here/bootstrap.sh"
inputs=()
for f in "${files[@]}"; do
  case $f in lang/std/typeclass/prelude.rz|lang/std/typeclass/concurrent.rz) continue;; esac
  inputs+=("$f")
done
files=("${inputs[@]}")
python3 -I "$here/mutate_types.py" "$tmp/broken" "${files[@]}"
broken=("$tmp"/broken/*.rz)
failed=0
for set in files broken; do
  if [[ $set == files ]]; then list=("${files[@]}"); else list=("${broken[@]}"); fi
  "$tmp/dump" "$base" "${list[@]}" | paste -d' ' - - > "$tmp/$set.rust"
  python3 -I "$oracle/check_oracle.py" "${list[@]}" | paste -d' ' - - > "$tmp/$set.py"
  ok=$(grep -c ' ok$' "$tmp/$set.py" || true); refused=$(grep -c ' refused ' "$tmp/$set.py" || true)
  paste -d'\t' "$tmp/$set.py" "$tmp/$set.rust" | awk -F'\t' -v set=$set '
    $1 == $2 { same++; next }
    { split($1, p, " "); split($2, r, " ") }
    p[1] == "==" && r[1] == "==" && p[2] == r[2] && r[3] == "refused" &&
      ($1 ~ / crashed / || $2 ~ /: unknown constructor [A-Z][A-Za-z0-9_]*$/ || $2 ~ / field\(s\), the pattern names [0-9]+$/) {
        trusted++; line = $2; sub(/^== [^ ]* refused [^ ]*\/broken\//, "", line); print "  bootstrap trusts the pattern, Rust refuses " line; next }
    { bad++; print "  DIFFERS: " $1 "\n       vs " $2 }
    END { printf "%s: %d same, %d where the bootstrap trusts a pattern, %d differ\n", set, same, trusted, bad; exit bad > 0 }
  ' > "$tmp/$set.report" || failed=1
  echo "$set: ${#list[@]} programs ($ok accepted, $refused refused by the bootstrap)"; cat "$tmp/$set.report"
done
exit $failed
