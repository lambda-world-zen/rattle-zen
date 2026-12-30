#!/bin/bash
# Git objects read in Gaucho, built by the frozen seed, beside the seed's own reader, on an ARM64 Mac with Rust:
#   bash gaucho/store/check/git.sh SEED_RELEASE_DIRECTORY
# git.py makes the repositories and compares every answer. Four readers made wrong must be noticed.
set -euo pipefail
[[ $# == 1 ]] || { echo 'usage: git.sh SEED_RELEASE_DIRECTORY' >&2; exit 2; }
root=$(cd "$(dirname "$0")/../../.." && pwd -P); here=$root/gaucho/store/check; seed=$1; export LC_ALL=C
account=$(eval echo "~$(id -un)"); export PATH="$account/.cargo/bin:$PATH" RUSTUP_HOME=${RUSTUP_HOME:-$account/.rustup} CARGO_HOME=${CARGO_HOME:-$account/.cargo}
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/git.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT
from=$seed/release/lang/fork/gaucho/src
mkdir "$work/crate"; cp "$from"/{syntax,capture,matrix,bindings,linked,check,resolve}.rs "$work/crate/"; cp -R "$from/identity" "$from/store" "$from/packages" "$work/crate/"
cp "$from/packages/cli.rs" "$work/crate/main.rs"
rustc --edition 2021 -O -A warnings "$work/crate/main.rs" -o "$work/packages" & w1=$!
rustc --edition 2021 -O -A warnings "$root/tools/gaucho-gitread/main.rs" -o "$work/reader" & w2=$!
cc -O1 -o "$work/launch" "$seed/release/lang/runtime/host/launch.c" & w3=$!
wait $w1; wait $w2; wait $w3
python3 -I "$here/git.py" make "$work/packages" "$work/reader" "$work/in"
staged() { mkdir "$work/$1" "$work/$1/out"; cp -R "$root/gaucho/compiler/syntax" "$root/gaucho/compiler/types" "$root/gaucho/std" "$root/gaucho/store" "$work/$1/"; cp "$here/git.gh" "$work/$1/main.gh"; }
build() { bash "$root/seed/build.sh" "$seed" "$work/$1/main.gh" "$work/$1/program" > "$work/$1/log" 2>&1 || { echo "FAIL $1 does not build"; head -c 3000 "$work/$1/log"; return 1; }; }
compared() { "$work/launch" /usr/bin/xxd "$work/$1/out" "$work/$1/program" "$work/in" "$work/$1/out" > "$work/$1/said" 2>&1 || true; python3 -I "$here/git.py" compare "$work/in" "$work/$1/out" ${2:-}; }
right() { staged right; build right && { s=$(date +%s); compared right || echo FAIL; echo "$(cat "$work/right/said"), $(( $(date +%s) - s )) s"; }; }
wrong() { # NAME FILE FROM TO
  staged "$1"; sed -i '' "s/$3/$4/" "$work/$1/store/$2.gh"
  ! cmp -s "$root/gaucho/store/$2.gh" "$work/$1/store/$2.gh" || { echo "FAIL $1: nothing was changed"; return; }
  build "$1" || return 0
  n=$(compared "$1" quiet)
  case $n in '0 differ') echo "FAIL $1 was not noticed";; *' differ') echo "wrong reader noticed: $1, $n";; *) echo "FAIL $1 did not run";; esac
}
right > "$work/s1" 2>&1 &
wrong unhashed repository 'if hash == id then' 'if True then' > "$work/s2" 2>&1 &
wrong unsummed inflate 'else if adler .* then Ok bytes' 'else if True then Ok bytes' > "$work/s3" 2>&1 &
wrong shifted repository '(back + 1) \* 128 + c' 'back * 128 + c' > "$work/s4" 2>&1 &
wrong anytree git 'if has == tree then' 'if True then' > "$work/s5" 2>&1 &
wait; cat "$work"/s[1-5]
! grep -q FAIL "$work"/s[1-5] && [[ $(cat "$work"/s[2-5] | grep -c '^wrong reader noticed') = 4 ]] && echo 'all as expected'
