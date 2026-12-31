#!/bin/bash
# The Rust parser (gaucho/src/syntax.rs) against the bootstrap parser (lang/compiler/hkt/rzc.py): the same tree,
# with every line and column, for every .rz program at the pinned revision and for broken copies of each.
#   lang/fork/gaucho/tools/syntax-check.sh RUSTC
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../../.." && pwd); rustc=${1:-rustc}
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
"$rustc" --edition 2021 -D warnings -O "$here/syntax_dump.rs" -o "$tmp/dump"
source "$here/bootstrap.sh"
python3 -I "$here/mutate.py" "$tmp/broken" "${files[@]}"
broken=("$tmp"/broken/*.rz)
failed=0
for set in files broken; do
  if [[ $set == files ]]; then list=("${files[@]}"); else list=("${broken[@]}"); fi
  "$tmp/dump" "${list[@]}" > "$tmp/$set.rust"; python3 -I "$oracle/syntax_oracle.py" "${list[@]}" > "$tmp/$set.py"
  refused=$(grep -c '^refused' "$tmp/$set.py" || true)
  if cmp -s "$tmp/$set.py" "$tmp/$set.rust"; then echo "$set: ${#list[@]} programs, $refused refused, same tree and refusals"
  else echo "$set: DIFFERS"; diff "$tmp/$set.py" "$tmp/$set.rust" | sed -n '1,20p' || true; failed=1; fi
done
exit $failed
