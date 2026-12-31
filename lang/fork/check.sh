#!/bin/bash
# Checks the Gaucho change after build.sh:
#  1. rustc accepts gaucho/src/front.rs as an ordinary Rust library, warnings refused;
#  2. the rebuilt compiler checks each examples/*.gh and prints exactly examples/*.out;
#  3. a .rt crate and a .rs crate compile to the same bytes with and without Gaucho.
#   lang/fork/check.sh WORK RUSTC
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
work=$(realpath "$1"); rustc=$2
new=$work/gaucho/out/bootstrap old=$work/base/out/bootstrap
failed=0
say() { printf '%-44s %s\n' "$1" "$2"; [ "$2" = ok ] || failed=1; }

tmp=${KEEP:-$(mktemp -d)}; [ "${KEEP:-}" ] || trap 'rm -rf "$tmp"' EXIT; mkdir -p "$tmp"
$rustc --edition 2021 --crate-type lib -D warnings "$here/gaucho/src/front.rs" -o "$tmp/libfront.rlib" &&
  say "rustc front.rs" ok || say "rustc front.rs" FAILED

for program in "$here"/examples/*.gh; do
  name=$(basename "$program" .gh)
  # The path printed is the one given, so run from examples/.
  (cd "$here/examples" && "$new" check "$name.gh" > "$tmp/$name.out" 2>&1; echo "exit $?" >> "$tmp/$name.out")
  if cmp -s "$tmp/$name.out" "$here/examples/$name.out"; then say "gaucho check $name.gh" ok
  else say "gaucho check $name.gh" "DIFFERS"; diff "$here/examples/$name.out" "$tmp/$name.out" | head -20; fi
done

# Each compiler builds core's interfaces, then the same two crates; their MIR must be the same bytes
# apart from the header, which names the compiler that wrote it.
library() {  # library COMPILER OUT: core's interfaces, written by this compiler
  local step
  for step in interface codegen-interface; do
    "$1" $step --library-crates core,os,access,heap,global,alloc,std --crate-name core \
      --output "$2/core.$step" "$work/base/src/rattle/library/core/src/lib.rt" || return 1
  done
}
body() { tail -n +2 "$1"; }
same_bytes() {  # same_bytes LABEL ROOT
  local compiler
  for compiler in old new; do
    "${!compiler}" mir --library-crates core,os,access,heap,global,alloc,std \
      --crate-name probe --interface "$tmp/$compiler/core.interface" \
      --codegen-interface "$tmp/$compiler/core.codegen-interface" --output "$tmp/$compiler/$1.mir" "$2" \
      > "$tmp/$compiler/$1.log" 2>&1 || { say "$1 with $compiler compiler" FAILED; head "$tmp/$compiler/$1.log"; return; }
  done
  cmp -s <(body "$tmp/old/$1.mir") <(body "$tmp/new/$1.mir") && say "$1 MIR unchanged" ok || say "$1 MIR unchanged" DIFFERS
}
for compiler in old new; do
  mkdir -p "$tmp/$compiler"; library "${!compiler}" "$tmp/$compiler" > "$tmp/$compiler/core.log" 2>&1 ||
    { say "core with $compiler compiler" FAILED; head "$tmp/$compiler/core.log"; }
done
same_bytes rt "$here/examples/unchanged/rt/lib.rt"
same_bytes rs "$here/examples/unchanged/rs/lib.rs"

[ $failed = 0 ] && echo "all as expected" || { echo "something differs"; exit 1; }
