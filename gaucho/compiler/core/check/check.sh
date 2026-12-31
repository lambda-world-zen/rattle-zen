#!/bin/bash
# core/bindings.gh, linked.gh, fuse.gh and tails.gh, built by the frozen 838259b seed, beside the seed's own bindings.rs and
# linked.rs, on every tracked program: parsed, checked, resolved and linked in Gaucho on one side, in the seed's Rust
# on the other, refusals included. On the Mini, which keeps the seed: bash check.sh [RELEASE_DIRECTORY]. Eight wrong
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
cp "$seed"/fork/gaucho/src/{syntax,check,matrix,capture,bindings,linked,lower,optimise,specialise}.rs "$here/witness.rs" "$work/rs/"
cp "$seed"/std/typeclass/{prelude,concurrent}.rz "$seed/std/host/host.gh" "$seed/std/integers/integers.gh" "$seed/std/text/text.gh" "$work/lib/"
# The witness reads the frozen passes, never the runtime they paste; one of them is private.
mkdir "$work/rs/runtime"; touch "$work"/rs/runtime/{host,glue,std,fiber,io}.rt
sed -i '' 's/^mod mutual {/pub mod mutual {/' "$work/rs/lower.rs"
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
wrongs=(capture-everything captures-reversed inner-name-lost superclass-skipped choices-reversed recover-as-bind raise-goes-on jump-short-of-arguments)
jobs=($rust)
build "$work/src" "$work/core" & jobs+=($!)
wrong capture-everything bindings 'if slot < start then' 'if slot < start + 1 then' & jobs+=($!)
wrong captures-reversed bindings '(NLam slot (reversed order) body)' '(NLam slot order body)' & jobs+=($!)
wrong inner-name-lost bindings 'match expr inner b v with' 'match expr scope b v with' & jobs+=($!)
wrong superclass-skipped linked 'classes methods) next super rest$' 'classes methods) id super rest' & jobs+=($!)
wrong choices-reversed linked 'mapPut out node (Cons e es)' 'mapPut out node es' & jobs+=($!)
wrong recover-as-bind fuse 'let tag = if recovering then "Err" else "Ok"' 'let tag = "Ok"' & jobs+=($!)
wrong raise-goes-on fuse 'body else skipped scene w (Place i at t) m$' 'body else bound scene w (Place i at t) slot x body' & jobs+=($!)
wrong jump-short-of-arguments tails 'if n == length args then Cons' 'if 0 < length args then Cons' & jobs+=($!)
bad=0; for j in "${jobs[@]}"; do wait "$j" || bad=1; done; [[ $bad == 0 ]] || exit 1
echo "built in $SECONDS s"
cd "$root"; list=$(find lang tools gaucho -type f \( -name '*.gh' -o -name '*.rz' \) | sort)
# A Gaucho program starts no other program: the frozen compiler still takes these and ours refuses them, so they are not compared.
starts='tools/gaucho-host-wired/no-program/|tools/gaucho-host-wired/refused/process-leaves\.gh|lang/fork/examples/grants/starts\.gh'
all=$(wc -l <<< "$list"); list=$(grep -vE "$starts" <<< "$list"); echo "left out $((all - $(wc -l <<< "$list"))) programs that ask to start another"
"$work/witness" "$work/lib" "$work/in" "$work/rust" $parts $list
limited() { env -i /usr/bin/perl -e 'alarm shift; exec @ARGV' "$@"; }
start=$SECONDS
for ((p = 0; p < parts; p++)); do limited 240 "$work/core" "$work/in/$p" "$work/gaucho/$p" > "$work/said.$p" & done; wait
# A type not known is shown as ? and a serial number, which depends on how each checker numbers its unknowns.
{ grep -rlE '^(captures )?refused .*\?[0-9]' "$work/rust" "$work/gaucho" || true; } | while read -r f; do sed -i '' -E '/^(captures )?refused /s/\?[0-9]+/?n/g' "$f"; echo "$f" >> "$work/numbered"; done
[[ ! -f $work/numbered ]] || echo "$(grep -c "^$work/rust" "$work/numbered") refusals compared without the number of an unknown type"
cp -R "$work/rust" "$work/rust.raw"; cp -R "$work/rust" "$work/rust.kept"
python3 -I "$here/fusion.py" "$work/rust" "$work/gaucho"
if ! diff -r "$work/rust" "$work/gaucho" > "$work/diff"; then
  echo "FAIL: $(diff -rq "$work/rust" "$work/gaucho" | wc -l) files differ after $((SECONDS - start)) s"; cat "$work"/said.*
  cd "$work"; diff -rq rust gaucho | awk '{print $2}' | head -30 | while read -r f; do echo "$f"; diff "$f" "gaucho/${f#rust/}" | cut -c1-300 | sed -n 2,5p || true; done; exit 1
fi
echo "every body, slot, entry and refusal the same; Gaucho $((SECONDS - start)) s in $parts parts"
for w in "${wrongs[@]}"; do
  for ((p = 0; p < parts; p++)); do mkdir "$work/$w/out/$p"; limited 60 "$work/$w/core" "$work/in/$p" "$work/$w/out/$p" > /dev/null & done; wait || true
  python3 -I "$here/fusion.py" "$work/rust.raw" "$work/$w/out" > /dev/null; rm -rf "$work/rust.raw"; cp -R "$work/rust.kept" "$work/rust.raw"
  n=$({ diff -rq "$work/rust" "$work/$w/out" || true; } | wc -l | tr -d ' ')
  if [[ $n -gt 1 ]]; then echo "wrong copy noticed: $w, $n files differ"; else echo "FAIL $w was not noticed"; bad=1; fi
done
[[ $bad == 0 ]] && echo "all as expected in $SECONDS s"
exit $bad
