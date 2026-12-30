#!/bin/bash
# The store written in Gaucho, built by the frozen seed, beside the seed's own store, on an ARM64 Mac with Rust:
#   bash gaucho/store/check/check.sh SEED_RELEASE_DIRECTORY
# check.py and package.py make the cases and compare every answer. Six stores made wrong must be noticed.
set -euo pipefail
[[ $# == 1 ]] || { echo 'usage: check.sh SEED_RELEASE_DIRECTORY' >&2; exit 2; }
root=$(cd "$(dirname "$0")/../../.." && pwd -P); here=$root/gaucho/store/check; seed=$1; export LC_ALL=C
account=$(eval echo "~$(id -un)"); export PATH="$account/.cargo/bin:$PATH" RUSTUP_HOME=${RUSTUP_HOME:-$account/.rustup} CARGO_HOME=${CARGO_HOME:-$account/.cargo}
work=$(cd "$(mktemp -d)" && pwd -P); trap 'rm -rf "$work"' EXIT
from=$seed/release/lang/fork/gaucho/src
witness() { # NAME: the seed's own sources behind their test driver
  mkdir "$work/crate-$1"; cp "$from"/{syntax,capture,matrix,bindings,linked,check,resolve}.rs "$work/crate-$1/"; cp -R "$from/identity" "$from/store" "$from/packages" "$work/crate-$1/"
  cp "$from/$1/cli.rs" "$work/crate-$1/main.rs"; rustc --edition 2021 -O -A warnings "$work/crate-$1/main.rs" -o "$work/$1"
}
witness store & w1=$!; witness packages & w2=$!; wait $w1; wait $w2
staged() { mkdir "$work/$1"; cp -R "$root/gaucho/compiler/syntax" "$root/gaucho/compiler/types" "$root/gaucho/std" "$root/gaucho/store" "$work/$1/"; cp "$here/$2.gh" "$work/$1/main.gh"; }
build() { bash "$root/seed/build.sh" "$seed" "$work/$1/main.gh" "$work/$1/program" > "$work/$1/log" 2>&1 || { echo "FAIL $1 does not build"; head -c 2000 "$work/$1/log"; return 1; }; }
compared() { # MAIN FOLDER [quiet]
  if [[ $1 = main ]]; then python3 -I "$here/check.py" "$work/store" "$work/$2/program" "$work/$2/run" ${3:-}
  else python3 -I "$here/package.py" "$work/packages" "$work/store" "$seed/release/lang/std/typeclass/prelude.rz" "$work/$2/program" "$work/$2/run" ${3:-}; fi
}
right() { staged "right-$1" "$1"; build "right-$1" && compared "$1" "right-$1" || echo FAIL; }
wrong() { # MAIN NAME FILE FROM TO
  staged "$2" "$1"; sed -i '' "s/$4/$5/" "$work/$2/store/$3.gh"
  ! diff -q "$root/gaucho/store/$3.gh" "$work/$2/store/$3.gh" > /dev/null || { echo "FAIL $2: nothing was changed"; return; }
  build "$2" || return 0
  n=$(compared "$1" "$2" quiet)
  case $n in '0 differ') echo "FAIL $2 was not noticed";; *' differ') echo "wrong store noticed: $2, $n";; *) echo "FAIL $2 did not run";; esac
}
right main > "$work/s1" 2>&1 &
right package > "$work/s2" 2>&1 &
wrong main damaged objects 'if objectId bytes == id then' 'if True then' > "$work/s3" 2>&1 &
wrong main callers invalidate '(Cons user pending)' 'pending' > "$work/s4" 2>&1 &
wrong main places data 'wanted (i + 1) (if name' 'wanted i (if name' > "$work/s5" 2>&1 &
wrong package stale manifest 'if fresh == locked then' 'if True then' > "$work/s6" 2>&1 &
wrong package zeros manifest 'code b 0 == 48' 'False' > "$work/s7" 2>&1 &
wrong package joined index 'mapPut objects id bytes' 'if mapHas rows "old\\tBox0" then objects else mapPut objects id bytes' > "$work/s8" 2>&1 &
wait; cat "$work"/s[1-8]
! grep -q FAIL "$work"/s[1-8] && [[ $(cat "$work"/s[1-8] | grep -c '^wrong store noticed') = 6 && $(cat "$work"/s[12] | grep -c ' 0 differ') = 2 ]] && echo 'all as expected'
