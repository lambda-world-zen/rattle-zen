#!/bin/bash
# The fill search for typed holes, built with rustc from the compiler's own modules plus search/, run on
# cases/NAME.gh and compared with cases/NAME.out (the report, the fills and "exit N"). Two runs of chain.gh
# more: one on a step budget of 50 and one with its cancel file already present; both must stop with exit 3.
#   search/check.sh [--print]
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
root=$(cd ../../../../.. && pwd)
src=..
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/crate/identity" "$work/crate/store/index" "$work/crate/search"
cp "$src/syntax.rs" "$src/capture.rs" "$src/matrix.rs" "$src/bindings.rs" "$src/linked.rs" "$src/resolve.rs" "$work/crate/"
cp "$src/check.rs" "$work/crate/check.rs"
grep -q 'fn scheme_view' "$src/check.rs" || cat "$root/tools/gaucho-identity/view.rs" >> "$work/crate/check.rs"
cp "$src"/identity/{mod,encode,sha256,store}.rs "$work/crate/identity/"
cp "$src"/store/{mod,data,git,lock,invalidate,index}.rs "$work/crate/store/"
cp "$src/store/index/search.rs" "$work/crate/store/index/"
cp mod.rs "$work/crate/search/"
cp main.rs "$work/crate/main.rs"
rustc --edition 2021 -O -D warnings "$work/crate/main.rs" -o "$work/fill"
lib=$root/lang/std/typeclass/prelude.rz
fails=0
run() { # NAME FILE [OPTIONS...]
  local n=$1 f=$2; shift 2
  set +e
  (cd cases && "$work/fill" "$@" "$lib" "$f") > "$work/$n.got" 2>&1
  echo "exit $?" >> "$work/$n.got"
  set -e
  if [[ $print == 1 ]]; then echo "== $n"; cat "$work/$n.got"
  elif diff -u "cases/$n.out" "$work/$n.got"; then echo "$n: as expected"
  else fails=$((fails + 1)); fi
}
print=0; [[ ${1:-} == --print ]] && print=1
for f in cases/*.gh; do n=$(basename "$f" .gh); run "$n" "$n.gh"; done
run chain-budget chain.gh --budget 50
touch "$work/cancel"
run chain-cancel chain.gh --cancel "$work/cancel"
[[ $print == 1 ]] && exit 0
[[ $fails == 0 ]] && echo "all as expected" || { echo "$fails case(s) differ"; exit 1; }
