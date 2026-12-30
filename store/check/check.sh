#!/bin/bash
# The store written in Gaucho, built by the frozen seed, beside the seed's own store, on an ARM64 Mac with Rust:
#   bash gaucho/store/check/check.sh SEED_RELEASE_DIRECTORY
# check.py makes the cases and compares every answer. Three stores made wrong must be noticed.
set -euo pipefail
[[ $# == 1 ]] || { echo 'usage: check.sh SEED_RELEASE_DIRECTORY' >&2; exit 2; }
root=$(cd "$(dirname "$0")/../../.." && pwd -P); seed=$1; export LC_ALL=C
account=$(eval echo "~$(id -un)"); export PATH="$account/.cargo/bin:$PATH" RUSTUP_HOME=${RUSTUP_HOME:-$account/.rustup} CARGO_HOME=${CARGO_HOME:-$account/.cargo}
work=$(cd "$(mktemp -d)" && pwd -P); trap 'rm -rf "$work"' EXIT
from=$seed/release/lang/fork/gaucho/src
mkdir "$work/crate"
cp "$from"/{syntax,capture,matrix,bindings,linked,check,resolve}.rs "$work/crate/"; cp -R "$from/identity" "$from/store" "$work/crate/"; cp "$from/store/cli.rs" "$work/crate/main.rs"
rustc --edition 2021 -O -A warnings "$work/crate/main.rs" -o "$work/witness"
staged() { mkdir "$work/$1"; cp -R "$root/gaucho/compiler/syntax" "$root/gaucho/std" "$root/gaucho/store" "$root/gaucho/store/check/main.gh" "$work/$1/"; }
build() { bash "$root/seed/build.sh" "$seed" "$work/$1/main.gh" "$work/$1/program" > "$work/$1/log" 2>&1 || { echo "FAIL $1 does not build"; head -c 2000 "$work/$1/log"; return 1; }; }
wrong() { # NAME FILE FROM TO
  staged "$1"; sed -i '' "s/$3/$4/" "$work/$1/store/$2.gh"
  ! diff -q "$root/gaucho/store/$2.gh" "$work/$1/store/$2.gh" > /dev/null || { echo "FAIL $1: nothing was changed"; return; }
  build "$1" || return 0
  n=$(python3 -I "$root/gaucho/store/check/check.py" "$work/witness" "$work/$1/program" "$work/$1/run" quiet)
  [[ $n = '0 differ' ]] && echo "FAIL $1 was not noticed" || echo "wrong store noticed: $1, $n"
}
wrong damaged objects 'if objectId bytes == id then' 'if True then' > "$work/w1" &
wrong callers invalidate '(Cons user pending)' 'pending' > "$work/w2" &
wrong places data 'wanted (i + 1) (if name' 'wanted i (if name' > "$work/w3" &
bad=0; staged right; build right && python3 -I "$root/gaucho/store/check/check.py" "$work/witness" "$work/right/program" "$work/run" || bad=1
wait; cat "$work"/w[123]; [[ $(cat "$work"/w[123] | grep -c '^wrong store noticed') = 3 ]] || bad=1
[[ $bad = 0 ]] && echo 'all as expected'; exit $bad
