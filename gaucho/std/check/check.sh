#!/bin/bash
# The standard modules written in Gaucho, built by the frozen seed, on an ARM64 Mac:
#   bash gaucho/std/check/check.sh SEED_RELEASE_DIRECTORY
# The library compared with the seed, collections against the seed's own, digests against shasum's, the grant table against the receiver's answers, saved once, trees and
# class laws against their definitions, and every refused example refused in its own words.
set -euo pipefail
# Before landing a library change on Zen, stage it and run:
#   bash gaucho/std/check/check.sh --before-commit
# Use a private snapshot so the shared branch stays untouched until it passes.
if [[ ${1:-} == --before-commit && $# == 1 ]]; then
  cd "$(dirname "$0")/../../.."
  inputs=(gaucho seed tools/gaucho-seed-manifest tools/gaucho-std-wired
          tools/gaucho-rust-answers/grants.tar.xz lang/std/typeclass/refused)
  git diff --quiet -- "${inputs[@]}" || { echo 'Stage the library and its inputs before checking.' >&2; exit 1; }
  candidate=$(git commit-tree "$(git write-tree)" -p HEAD -m 'Check staged Gaucho library')
  tools/run-heavy.sh --kind tests --needs gaucho-seed --commit "$candidate" --paths "${inputs[@]}" -- \
    bash -c 'for s in /Volumes/TB4/zen-seed ~/zen-seed; do [[ ! -d $s/candidate-838259b ]] || exec bash gaucho/std/check/check.sh "$s/candidate-838259b"; done; echo "no frozen seed here" >&2; exit 1'
  git diff --quiet "$candidate" -- "${inputs[@]}" && git diff --cached --quiet "$candidate" -- "${inputs[@]}" ||
    { echo 'Library inputs changed during the run. Check again.' >&2; exit 1; }
  exit 0
fi
[[ $# == 1 ]] || { echo 'usage: check.sh SEED_RELEASE_DIRECTORY | --before-commit' >&2; exit 2; }
root=$(cd "$(dirname "$0")/../../.." && pwd -P); here=$root/gaucho/std/check; seed=$1; export LC_ALL=C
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
  hash() { shasum -a "$1" < "$work/digests/text" | cut -d' ' -f1; }; : > "$work/digests/text"
  for n in $(seq 0 69) 40000; do perl -e 'print "\xc3\xa9" x $ARGV[0]' "$n" > "$work/digests/text"; echo "$n $(hash 256) $(hash 1)"; done > "$work/digests/want"
  same digests "$work/digests/want" "$work/digests/out" '71 lengths as shasum has them'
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
  # The steps and what the receiver's own table answered, saved once (tools/gaucho-rust-answers).
  mkdir "$work/rust"; cd "$work/rust"; xz -dc "$root/tools/gaucho-rust-answers/grants.tar.xz" | tar -xpf -; cp in/trace "$work/trace"; mv want answers; mv answers/answers want
  [[ -s want && $(wc -l < want) == $(wc -l < "$work/trace") ]] || { echo 'FAIL the saved answers do not fit the steps'; return; }
  table - table > said.right &
  wrongtable uncounted '(left - length)' 'left' > said.1 &
  wrongtable kept-after-revoke 'peer == pair who object' 'False' > said.2 &
  wrongtable any-call 'if key == pair peer call then' 'if True then' > said.3 &
  wrongtable callers-time 'smaller until (upTo now ms)' 'until' > said.4 &
  wait; cat said.*
  same grants want "$work/table/out/answers" "$(wc -l < want | tr -d ' ') steps as the receiver, $(cut -d' ' -f1 want | sort | uniq -c | awk '{printf "%s%s %s", (NR>1?", ":""), $2, $1}')"
}
trees() { staged trees "$here/trees.gh"; build trees || return 0; "$work/trees/program" > "$work/trees/out"; same trees "$here/trees.out" "$work/trees/out" 'balanced, ordered, and older versions kept'; }
laws() {
  staged laws "$here/laws.gh"
  build laws || return 1
  "$work/laws/program" > "$work/laws/out" || return 1
  same laws "$here/laws.out" "$work/laws/out" 'Option, Result and Effect keep them, a false functor is caught'
  # The seed uses its own handwritten prelude. Build the same samples
  # again through the installed compiler with the new prelude.
  local driver
  driver=$(bash "$root/gaucho/tools/made.sh" "$work" "$seed") || { echo 'FAIL building the native command'; return 1; }
  "$driver" build "$work/laws/main.gh" -o "$work/laws/derived" || { echo 'FAIL building the derived laws'; return 1; }
  "$work/laws/derived" > "$work/laws/actual" || { echo 'FAIL running the derived laws'; return 1; }
  same mappings "$work/laws/out" "$work/laws/actual" 'generated and handwritten mappings agree on None, Some, Err and Ok'
}
refusals() { # Every example the class design refuses.
  mkdir "$work/refused"; n=0
  for f in "$root"/lang/std/typeclass/refused/*.rz; do ( k=$(basename "$f" .rz); mkdir "$work/refused/$k"; cp "$f" "$work/refused/$k/main.gh"
    bash "$root/seed/build.sh" "$seed" "$work/refused/$k/main.gh" "$work/refused/$k/program" > "$work/refused/$k/log" 2>&1 && echo BUILT > "$work/refused/$k/said" || grep 'main.gh:[0-9]*:' "$work/refused/$k/log" | head -1 | sed 's/.*main.gh:/line /' > "$work/refused/$k/said" ) & done; wait
  for d in "$work"/refused/*/; do echo "$(basename "$d"): $(cat "$d/said")"; done > "$work/refused.out"
  same refusals "$here/refused.out" "$work/refused.out" "$(grep -c ': line' "$work/refused.out") programs refused, each for its own reason"
}
library() {
  l=$seed/release/native/rattle-aarch64-macos/library/gaucho
  for f in text.gh integers.gh; do
    cmp "$l/$f" "$root/gaucho/std/${f%.*}.gh" || echo "FAIL $f"
  done
  # The frozen library predates shared values and still permits launching
  # a process. Since 31 December the current host gained only comments on the
  # file operations and the plain type FailedGrant. Pin both versions separately.
  (cd "$root/gaucho/std" && shasum -a 256 -c - >/dev/null <<SUMS
0f1edc5ec1ee40b3563ef25d7c2a8edf88db1b33e6af707aa1bb9cf84a78e594  $l/concurrent.rz
4052a8ad9b35e203b90cedefda7417c45e28583972ab89356bd03deb4c225d80  concurrent.gh
8b70e032d3d3220af387d53b8c44db984659c5be81a1d08ec911128ae78473fc  $l/host.gh
59f3a04944a60ced7f89ac6e01987be516fc3e7f93a74fb8f7f52f029b46d01b  host.gh
SUMS
  ) || echo "FAIL host or concurrent library differs from its reviewed version"
  # Apply only the two intended replacements to a copy of the seed.
  sed '
    /^data Option a = None | Some a$/s/$/ deriving Functor/
    /^data Result e a = Err e | Ok a$/s/$/ deriving Functor/
    /^instance Functor Option$/,/^$/d
    /^instance Functor (Result e)$/,/^$/d
  ' "$l/prelude.rz" > "$work/expected.gh"
  same prelude "$work/expected.gh" "$root/gaucho/std/prelude.gh" 'only the two Functor instances differ from the seed'
}
for part in library collections digests grants trees laws refusals; do ( $part ) > "$work/said.$part" 2>&1 & done; wait
cat "$work"/said.*; good=$(cat "$work"/said.* | grep -vc '^FAIL' || true)
! grep -q FAIL "$work"/said.* && [[ $good = 12 ]] && echo 'all as expected'
