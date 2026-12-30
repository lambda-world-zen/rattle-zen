#!/bin/bash
# core/bindings.gh, built by the frozen 838259b seed, beside the seed's own bindings.rs, on every tracked program the
# seed accepts: parsed, checked and resolved in Gaucho on one side, in the seed's Rust on the other. On the Mini,
# which keeps the seed: bash check.sh [RELEASE_DIRECTORY]. Three resolvers made wrong must be noticed.
set -euo pipefail
[[ $(uname -sm) == 'Darwin arm64' ]] || { echo 'needs an Apple silicon Mac'; exit 76; }
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../../.." && pwd)
release=${1:-/Volumes/TB4/zen-seed/candidate-838259b}
[[ -d $release ]] || { echo "no frozen seed at $release"; exit 76; }
account=$(eval echo "~$(id -un)"); export LC_ALL=C PATH="$account/.cargo/bin:$PATH"
export RUSTUP_HOME=${RUSTUP_HOME:-$account/.rustup} CARGO_HOME=${CARGO_HOME:-$account/.cargo}
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/core-check.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT
parts=6; mkdir -p "$work"/{rs,lib,src}; for ((p = 0; p < parts; p++)); do mkdir -p "$work"/{in,rust,gaucho}/$p; done
seed=$release/release/lang
cp "$seed"/fork/gaucho/src/{syntax,check,matrix,bindings}.rs "$here/witness.rs" "$work/rs/"
cp "$seed"/std/typeclass/{prelude,concurrent}.rz "$seed/std/host/host.gh" "$seed/std/integers/integers.gh" "$seed/std/text/text.gh" "$work/lib/"
rustc --edition 2021 -O -A warnings "$work/rs/witness.rs" -o "$work/witness" & rust=$!
cp -R "$root"/gaucho/compiler/{syntax,types,core} "$work/src/"; rm -rf "$work/src/core/check"; cp "$here/main.gh" "$work/src/"
build() { bash "$root/seed/build.sh" "$release" "$1/main.gh" "$2" > "$2.log" 2>&1 || { echo "FAIL $2 does not build"; tail -40 "$2.log"; return 1; }; }
# Every build at once: the resolver and its three wrong copies.
wrong() { # NAME FROM TO
  local d=$work/$1; mkdir -p "$d/out"; cp -R "$work/src" "$d/"
  sed -i '' "s/$2/$3/" "$d/src/core/bindings.gh"
  if cmp -s "$work/src/core/bindings.gh" "$d/src/core/bindings.gh"; then echo "FAIL $1: nothing was changed"; return 1; fi
  build "$d/src" "$d/core"
}
wrongs=(capture-everything captures-reversed inner-name-lost)
jobs=($rust)
build "$work/src" "$work/core" & jobs+=($!)
wrong capture-everything 'if slot < start then' 'if slot < start + 1 then' & jobs+=($!)
wrong captures-reversed '(NLam slot (reversed order) body)' '(NLam slot order body)' & jobs+=($!)
wrong inner-name-lost 'match expr inner b v with' 'match expr scope b v with' & jobs+=($!)
bad=0; for j in "${jobs[@]}"; do wait "$j" || bad=1; done; [[ $bad == 0 ]] || exit 1
echo "built in $SECONDS s"
cd "$root"; list=$(find lang tools gaucho -type f \( -name '*.gh' -o -name '*.rz' \) | sort)
"$work/witness" "$work/lib" "$work/in" "$work/rust" $parts $list
limited() { env -i /usr/bin/perl -e 'alarm shift; exec @ARGV' "$@"; }
start=$SECONDS
for ((p = 0; p < parts; p++)); do limited 240 "$work/core" "$work/in/$p" "$work/gaucho/$p" > "$work/said.$p" & done; wait
if ! diff -r "$work/rust" "$work/gaucho" > "$work/diff"; then
  echo "FAIL: $(diff -rq "$work/rust" "$work/gaucho" | wc -l) files differ after $((SECONDS - start)) s"; cat "$work"/said.*; cut -c1-400 "$work/diff" | head -40; exit 1
fi
echo "every body and slot the same; Gaucho $((SECONDS - start)) s in $parts parts"
# A small part of the programs is enough to notice a wrong resolver.
mkdir "$work/some" "$work/some.rust"; for f in $(ls -S "$work/in/0" | tail -8); do cp "$work/in/0/$f" "$work/some/"; cp "$work/rust/0/$f" "$work/some.rust/"; done
for w in "${wrongs[@]}"; do
  limited 60 "$work/$w/core" "$work/some" "$work/$w/out" > /dev/null || true
  if diff -rq "$work/some.rust" "$work/$w/out" > /dev/null; then echo "FAIL $w was not noticed"; bad=1; else echo "wrong resolver noticed: $w"; fi
done
[[ $bad == 0 ]] && echo "all as expected in $SECONDS s"
exit $bad
