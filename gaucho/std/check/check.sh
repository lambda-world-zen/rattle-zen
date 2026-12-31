#!/bin/bash
# The standard modules written in Gaucho, built by the frozen seed, on an ARM64 Mac with Rust and Python:
#   bash gaucho/std/check/check.sh SEED_RELEASE_DIRECTORY
# The library carried over byte for byte, collections against the seed's own, digests against Python's, the grant table against the receiver's, trees and
# class laws against their definitions, and every refused example refused in its own words.
set -euo pipefail
[[ $# == 1 ]] || { echo 'usage: check.sh SEED_RELEASE_DIRECTORY' >&2; exit 2; }
root=$(cd "$(dirname "$0")/../../.." && pwd -P); here=$root/gaucho/std/check; seed=$1; export LC_ALL=C
account=$(eval echo "~$(id -un)"); export PATH="$account/.cargo/bin:$PATH" RUSTUP_HOME=${RUSTUP_HOME:-$account/.rustup} CARGO_HOME=${CARGO_HOME:-$account/.cargo}
work=$(cd "$(mktemp -d)" && pwd -P); trap 'rm -rf "$work"' EXIT
staged() { mkdir "$work/$1"; cp -R "$root/gaucho/compiler/syntax" "$root/gaucho/compiler/types" "$root/gaucho/std" "$root/gaucho/store" "$work/$1/"; cp "$2" "$work/$1/main.gh"; }
build() { bash "$root/seed/build.sh" "$seed" "$work/$1/main.gh" "$work/$1/program" > "$work/$1/log" 2>&1 || { echo "FAIL $1 does not build: $(head -c 900 "$work/$1/log")"; return 1; }; }
same() { cmp "$2" "$3" > "$work/$1.cmp" 2>&1 && echo "$1: $4" || { echo "FAIL $1 differs: $(head -c 400 "$work/$1.cmp")"; diff "$2" "$3" | head -${LINES_SHOWN:-8}; }; }

collections() { # The seed's own collections program, its built-ins replaced by these modules.
  staged collections "$here/collections.gh"; build collections || return 0
  "$work/collections/program" > "$work/collections/out"; same collections "$root/tools/gaucho-std-wired/collections.out" "$work/collections/out" 'every line as the built-in ones'
}
digests() {
  staged digests "$here/digest.gh"; build digests || return 0
  "$work/digests/program" > "$work/digests/out"
  python3 -I -c 'import hashlib
for n in [*range(70), 40000]: b = ("é" * n).encode(); print(n, hashlib.sha256(b).hexdigest(), hashlib.sha1(b).hexdigest())' > "$work/digests/want"
  same digests "$work/digests/want" "$work/digests/out" '71 lengths as Python has them'
}
table() { # GRANTS_FILE FOLDER: answers to the trace
  staged "$2" "$here/grants.gh"; [[ $1 = - ]] || cp "$1" "$work/$2/std/grants.gh"
  build "$2" || return 1
  mkdir "$work/$2/in" "$work/$2/out"; cp "$work/trace" "$work/$2/in/"; "$work/$2/program" "$work/$2/in" "$work/$2/out" > "$work/$2/said"
}
wrongtable() { # NAME FROM TO: a table made wrong must answer otherwise
  sed "s/$2/$3/" "$root/gaucho/std/grants.gh" > "$1.gh"
  ! cmp -s "$1.gh" "$root/gaucho/std/grants.gh" || { echo "FAIL $1: nothing was changed"; return; }
  table "$PWD/$1.gh" "$1" || return 0
  cmp -s want "$work/$1/out/answers" && echo "FAIL $1 was not noticed" || echo "wrong table noticed: $1"
}
grants() {
  r=$root/lang/remote; mkdir "$work/rust"; cd "$work/rust"
  rustc --edition=2021 -O --cap-lints=allow --crate-type=lib --crate-name protocol "$r/protocol/src/lib.rs" -o libprotocol.rlib
  rustc --edition=2021 -O --cap-lints=allow --crate-type=lib --crate-name grants "$r/grants/src/lib.rs" --extern protocol=libprotocol.rlib -o libgrants.rlib
  rustc --edition=2021 -O --cap-lints=allow "$here/grants.rs" -L . --extern protocol=libprotocol.rlib --extern grants=libgrants.rlib -o witness
  python3 -I "$here/grants.py" ./witness "$work/trace" want
  table - table > said.right &
  wrongtable uncounted '(left - length)' 'left' > said.1 &
  wrongtable kept-after-revoke 'peer == pair who object' 'False' > said.2 &
  wrongtable any-call 'if key == pair peer call then' 'if True then' > said.3 &
  wrongtable callers-time 'smaller until (upTo now ms)' 'until' > said.4 &
  wait; cat said.*
  same grants want "$work/table/out/answers" "$(wc -l < want | tr -d ' ') steps as the receiver, $(cut -d' ' -f1 want | sort | uniq -c | awk '{printf "%s%s %s", (NR>1?", ":""), $2, $1}')"
}
trees() { staged trees "$here/trees.gh"; build trees || return 0; "$work/trees/program" > "$work/trees/out"; same trees "$here/trees.out" "$work/trees/out" 'balanced, ordered, and older versions kept'; }
laws() { staged laws "$here/laws.gh"; build laws || return 0; "$work/laws/program" > "$work/laws/out"; same laws "$here/laws.out" "$work/laws/out" 'Option, Result and Effect keep them, a false functor is caught'; }
refusals() { # Every example the class design refuses.
  mkdir "$work/refused"; n=0
  for f in "$root"/lang/std/typeclass/refused/*.rz; do ( k=$(basename "$f" .rz); mkdir "$work/refused/$k"; cp "$f" "$work/refused/$k/main.gh"
    bash "$root/seed/build.sh" "$seed" "$work/refused/$k/main.gh" "$work/refused/$k/program" > "$work/refused/$k/log" 2>&1 && echo BUILT > "$work/refused/$k/said" || grep 'main.gh:[0-9]*:' "$work/refused/$k/log" | head -1 | sed 's/.*main.gh:/line /' > "$work/refused/$k/said" ) & done; wait
  for d in "$work"/refused/*/; do echo "$(basename "$d"): $(cat "$d/said")"; done > "$work/refused.out"
  same refusals "$here/refused.out" "$work/refused.out" "$(grep -c ': line' "$work/refused.out") programs refused, each for its own reason"
}
library() { # The classes, effects, text, numbers and host library, carried over as the seed has them.
  l=$seed/release/native/rattle-aarch64-macos/library/gaucho; n=0
  for f in prelude.rz concurrent.rz text.gh integers.gh host.gh; do cmp "$l/$f" "$root/gaucho/std/${f%.*}.gh" && n=$((n + 1)) || echo "FAIL $f"; done; echo "library: $n modules byte for byte the seed's"
}
for part in library collections digests grants trees laws refusals; do ( $part ) > "$work/said.$part" 2>&1 & done; wait
cat "$work"/said.*; good=$(cat "$work"/said.* | grep -vc '^FAIL' || true)
! grep -q FAIL "$work"/said.* && [[ $good = 11 ]] && echo 'all as expected'
