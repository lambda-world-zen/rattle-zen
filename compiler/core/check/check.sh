#!/bin/bash
# core/bindings.gh and core/linked.gh, built by the frozen 838259b seed, beside the seed's own bindings.rs and
# linked.rs, on every tracked program: parsed, checked, resolved and linked in Gaucho on one side, in the seed's Rust
# on the other, refusals included. On the Mini, which keeps the seed: bash check.sh [RELEASE_DIRECTORY]. Five wrong
# copies must be noticed.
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
cp "$seed"/fork/gaucho/src/{syntax,check,matrix,capture,bindings,linked}.rs "$here/witness.rs" "$work/rs/"
cp "$seed"/std/typeclass/{prelude,concurrent}.rz "$seed/std/host/host.gh" "$seed/std/integers/integers.gh" "$seed/std/text/text.gh" "$work/lib/"
rustc --edition 2021 -O -A warnings "$work/rs/witness.rs" -o "$work/witness" & rust=$!
cp -R "$root"/gaucho/compiler/{syntax,types,core} "$work/src/"; rm -rf "$work/src/core/check"; cp "$here/main.gh" "$work/src/"
build() { bash "$root/seed/build.sh" "$release" "$1/main.gh" "$2" > "$2.log" 2>&1 || { echo "FAIL $2 does not build"; tail -40 "$2.log"; return 1; }; }
# Every build at once: the resolver and its wrong copies.
wrong() { # NAME FILE FROM TO
  local d=$work/$1; mkdir -p "$d/out"; cp -R "$work/src" "$d/"
  sed -i '' "s/$3/$4/" "$d/src/core/$2.gh"
  if cmp -s "$work/src/core/$2.gh" "$d/src/core/$2.gh"; then echo "FAIL $1: nothing was changed"; return 1; fi
  build "$d/src" "$d/core"
}
wrongs=(capture-everything captures-reversed inner-name-lost superclass-skipped choices-reversed)
jobs=($rust)
build "$work/src" "$work/core" & jobs+=($!)
wrong capture-everything bindings 'if slot < start then' 'if slot < start + 1 then' & jobs+=($!)
wrong captures-reversed bindings '(NLam slot (reversed order) body)' '(NLam slot order body)' & jobs+=($!)
wrong inner-name-lost bindings 'match expr inner b v with' 'match expr scope b v with' & jobs+=($!)
wrong superclass-skipped linked 'classes methods) next super rest$' 'classes methods) id super rest' & jobs+=($!)
wrong choices-reversed linked 'mapPut out node (Cons e es)' 'mapPut out node es' & jobs+=($!)
bad=0; for j in "${jobs[@]}"; do wait "$j" || bad=1; done; [[ $bad == 0 ]] || exit 1
echo "built in $SECONDS s"
cd "$root"; list=$(find lang tools gaucho -type f \( -name '*.gh' -o -name '*.rz' \) | sort)
"$work/witness" "$work/lib" "$work/in" "$work/rust" $parts $list
limited() { env -i /usr/bin/perl -e 'alarm shift; exec @ARGV' "$@"; }
start=$SECONDS
for ((p = 0; p < parts; p++)); do limited 240 "$work/core" "$work/in/$p" "$work/gaucho/$p" > "$work/said.$p" & done; wait
# A type not known is shown as ? and a serial number, which depends on how each checker numbers its unknowns.
{ grep -rlE '^(captures )?refused .*\?[0-9]' "$work/rust" "$work/gaucho" || true; } | while read -r f; do sed -i '' -E '/^(captures )?refused /s/\?[0-9]+/?n/g' "$f"; echo "$f" >> "$work/numbered"; done
[[ ! -f $work/numbered ]] || echo "$(grep -c "^$work/rust" "$work/numbered") refusals compared without the number of an unknown type"
if ! diff -r "$work/rust" "$work/gaucho" > "$work/diff"; then
  echo "FAIL: $(diff -rq "$work/rust" "$work/gaucho" | wc -l) files differ after $((SECONDS - start)) s"; cat "$work"/said.*
  cd "$work"; diff -rq rust gaucho | awk '{print $2}' | head -30 | while read -r f; do echo "$f"; diff "$f" "gaucho/${f#rust/}" | cut -c1-300 | sed -n 2,5p || true; done; exit 1
fi
echo "every body, slot, entry and refusal the same; Gaucho $((SECONDS - start)) s in $parts parts"
# A small part of the programs is enough to notice a wrong resolver.
mkdir "$work/some" "$work/some.rust"; for f in lang~std~typeclass~examples~generic.rz lang~examples~concurrent.gh $(ls -S "$work/in/0" | tail -6); do cp "$work"/in/*/$f "$work/some/"; cp "$work"/rust/*/$f "$work/some.rust/"; done
for w in "${wrongs[@]}"; do
  limited 60 "$work/$w/core" "$work/some" "$work/$w/out" > /dev/null || true
  if diff -rq "$work/some.rust" "$work/$w/out" > /dev/null; then echo "FAIL $w was not noticed"; bad=1; else echo "wrong copy noticed: $w"; fi
done
[[ $bad == 0 ]] && echo "all as expected in $SECONDS s"
exit $bad
