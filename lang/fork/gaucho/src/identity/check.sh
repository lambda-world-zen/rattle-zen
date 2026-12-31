#!/bin/bash
# Checks the compiler's identity module against the standalone tool it was ported from, the built-in
# SHA-256 against shasum, and the store's refusals. Needs rustc (on a Mac: ~/.cargo/bin).
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
root=$(cd ../../../../.. && pwd)
src=..
tool=$root/tools/gaucho-identity
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The module as the crate holds it; until check.rs carries the scheme view, the tool's view.rs is appended.
mkdir -p "$work/crate/identity" "$work/tool"
cp "$src/syntax.rs" "$src/matrix.rs" "$src/bindings.rs" "$src/linked.rs" "$work/crate/"
if grep -q 'fn scheme_view' "$src/check.rs"; then cp "$src/check.rs" "$work/crate/"; else cat "$src/check.rs" "$tool/view.rs" > "$work/crate/check.rs"; fi
cp mod.rs encode.rs sha256.rs store.rs "$work/crate/identity/"
cp cli.rs "$work/crate/main.rs"
rustc --edition 2021 -D warnings "$work/crate/main.rs" -o "$work/identity"

# Both encoders must use the same assembled checker.
cp "$src/syntax.rs" "$src/matrix.rs" "$src/bindings.rs" "$src/linked.rs" "$tool/main.rs" "$work/tool/"
cp "$work/crate/check.rs" "$work/tool/"
rustc --edition 2021 "$work/tool/main.rs" -o "$work/encode"

id=$work/identity
fail=0
say() { echo "$*"; }
bad() { echo "FAIL $*"; fail=1; }

# 1. Same bytes as the standalone encoder for every definition of every fixture.
n=0
for f in "$tool"/*.gh; do
  "$id" list "$f" > "$work/list" || { bad "list $(basename "$f")"; continue; }
  while read -r hash name; do
    "$id" encode "$f" "$name" > "$work/a"
    "$work/encode" "$f" "$name" > "$work/b"
    cmp -s "$work/a" "$work/b" || bad "$(basename "$f") $name differs from the standalone tool"
    [ "$(shasum -a 256 < "$work/a" | cut -c1-64)" = "$hash" ] || bad "$(basename "$f") $name id is not the SHA-256 of its bytes"
    n=$((n+1))
  done < "$work/list"
done
say "encoder: $n definitions in $(ls "$tool"/*.gh | wc -l | tr -d ' ') fixtures, same bytes as the standalone tool"

# 2. Renames keep identities, semantic edits change them (on the tool's own example).
base=$tool/example.gh
"$id" list "$base" | sort -k2 > "$work/ref"
sed 's/walk/looping/g; s/combine/apply/g; s/step/addTwo/g' "$base" > "$work/renamed.gh"
"$id" list "$work/renamed.gh" | cut -d' ' -f1 | sort > "$work/r1"; cut -d' ' -f1 "$work/ref" | sort > "$work/r0"
cmp -s "$work/r0" "$work/r1" && say "rename: every identity kept" || bad "rename changed an identity"
sed 's/+ 2/+ 3/' "$base" > "$work/edited.gh"
[ "$("$id" encode "$work/edited.gh" | shasum -a 256)" != "$("$id" encode "$base" | shasum -a 256)" ] && say "edit: main's identity changed" || bad "edit kept main's identity"

# 3. Built-in SHA-256 against shasum at block edges.
python3 -I - "$work/sha" <<'PY'
import os, sys
d = sys.argv[1]; os.makedirs(d)
for n in [0, 1, 3, 55, 56, 57, 63, 64, 65, 119, 120, 128, 1000, 100000]:
    open(f'{d}/{n}', 'wb').write(os.urandom(n))
PY
k=0
for f in "$work"/sha/*; do
  [ "$("$id" sha < "$f")" = "$(shasum -a 256 < "$f" | cut -c1-64)" ] || bad "sha256 of $(basename "$f") bytes"
  k=$((k+1))
done
say "sha256: $k lengths match shasum"

# 4. Store: verified reads, unique prefixes, refusals with no bytes.
st=$work/store
a=$("$id" encode "$base" | "$id" put "$st")
b=$("$id" encode "$work/edited.gh" | "$id" put "$st")
[ "$("$id" encode "$base" | "$id" put "$st")" = "$a" ] || bad "second put of same bytes"
"$id" get "$st" "$a" | cmp -s - <("$id" encode "$base") || bad "get full id"
"$id" get "$st" "${a:0:12}" | cmp -s - <("$id" encode "$base") || bad "get by prefix"
common=""; for i in $(seq 1 64); do [ "${a:0:$i}" = "${b:0:$i}" ] && common=${a:0:$i}; done
for i in $(seq 1 20); do printf 'gaucho-data-v1\0%s' "$i" | "$id" put "$st" > /dev/null; done   # 22 objects: some first digit repeats
refuse() { local want=$1; shift; if out=$("$id" "$@" 2> "$work/err"); then bad "$want accepted"; elif [ -n "$out" ]; then bad "$want gave bytes"; elif ! grep -q "$want" "$work/err"; then bad "$want: $(cat "$work/err")"; else say "refused: $(cat "$work/err")"; fi; }
for p in 0 1 2 3 4 5 6 7 8 9 a b c d e f; do   # a one-digit prefix shared by two objects
  if [ "$(ls "$st" | grep -c "^$p")" -ge 2 ]; then refuse ambiguous get "$st" "$p"; amb=1; break; fi
done
[ "${amb:-}" = 1 ] || bad "no ambiguous prefix exercised"
[ -n "$common" ] && refuse ambiguous get "$st" "$common"
refuse missing get "$st" 0000000000000000000000000000000000000000000000000000000000000000
refuse "invalid prefix" get "$st" XYZ
refuse "invalid prefix" get "$st" ""
cp "$st/$a" "$work/keep"; chmod u+w "$st/$a"; printf 'x' >> "$st/$a"
refuse corrupt get "$st" "$a"
cp "$work/keep" "$st/$a"
printf 'not an identity' | "$id" put "$st" > "$work/odd"
refuse "unknown object kind" get "$st" "$(cat "$work/odd")"
rm "$st/$b"; ln -s "$st/$a" "$st/$b"
refuse "invalid object file" get "$st" "$b"

[ $fail = 0 ] && echo "all as expected" || { echo "differences found"; exit 1; }
