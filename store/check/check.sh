#!/bin/bash
# The store written in Gaucho, built by the frozen seed, beside the seed's own store, on an ARM64 Mac, no Rust:
#   bash gaucho/store/check/check.sh SEED_RELEASE_DIRECTORY
# The cases and the seed's answers are saved; every answer and refusal is compared word for word. Six stores made wrong must be noticed.
set -euo pipefail
[[ $# == 1 ]] || { echo 'usage: check.sh SEED_RELEASE_DIRECTORY' >&2; exit 2; }
root=$(cd "$(dirname "$0")/../../.." && pwd -P); here=$root/gaucho/store/check; seed=$1; export LC_ALL=C
work=$(cd "$(mktemp -d)" && pwd -P); trap 'rm -rf "$work"' EXIT
# What went in and what the seed's own store answered, saved once (tools/gaucho-rust-answers/save.sh).
answers() { mkdir "$work/$1"; xz -dc "$root/tools/gaucho-rust-answers/$1.tar.xz" | tar -xpf - -C "$work/$1"; [[ -s $work/$1/in/plan && -n $(ls "$work/$1/want") ]] || { echo "FAIL no saved answers for $1"; exit 1; }; }
answers store; answers package
staged() { mkdir "$work/$1"; cp -R "$root/gaucho/compiler/syntax" "$root/gaucho/compiler/types" "$root/gaucho/std" "$root/gaucho/store" "$work/$1/"; cp "$here/$2.gh" "$work/$1/main.gh"; }
build() { bash "$root/seed/build.sh" "$seed" "$work/$1/main.gh" "$work/$1/program" > "$work/$1/log" 2>&1 || { echo "FAIL $1 does not build"; head -c 2000 "$work/$1/log"; return 1; }; }
files() { (cd "$1" 2>/dev/null && find . -type f | sort | tr '\n' '\0' | xargs -0 shasum -a 256); } # what a folder holds
compared() { # MAIN FOLDER [quiet]
  local kind=store in out n=0 differ=0 line name f want got; [[ $1 = main ]] || kind=package
  in=$work/$kind/in out=$work/$2/out; mkdir "$out"; : > "$work/$2/same"; : > "$work/$2/differ"
  env -i "$work/$2/program" "$in" "$out" > "$work/$2/ran" 2>&1 || true
  while IFS= read -r line; do
    name=${line%% *}
    if [[ $kind = store ]]; then want=$work/store/want/$n got=$out/$n; else f=${line#* }; want=$work/package/want/$f got=$out/$f/said; fi
    n=$((n + 1)); [[ -f $want ]] || { echo "FAIL no saved answer for: $line"; return 1; }
    if [[ -f $got ]] && fits "$name" "$want" "$got"; then echo "$name $(head -c 2 "$want" | tr -d '\n')" >> "$work/$2/same"
    else differ=$((differ + 1)); { echo "DIFFERS $line"; head -c 200 "$want"; echo; [[ ! -f $got ]] || head -c 200 "$got"; echo; } >> "$work/$2/differ"; fi
  done < "$in/plan"
  # The files a store wrote: the same names and bytes as the seed's.
  if [[ $kind = package ]]; then
    for f in $(awk '$1 == "store" { print $2 }' "$in/plan"); do
      [[ $(cat "$work/package/want/$f") == ok ]] || continue
      cmp -s <(files "$in/$f/store") <(files "$out/$f/store") || { differ=$((differ + 1)); echo "DIFFERS store files $f" >> "$work/$2/differ"; }
    done
    # What the first store says after ok, the imports and names of a program with two versions of one package, was read by
    # the seed's own compiler when two.want was saved: it took them, and refused one version given for the other.
    f=$(awk '$1 == "store" { print $2; exit }' "$in/plan"); cmp -s "$here/two.want" "$out/$f/said" || { differ=$((differ + 1)); echo "DIFFERS what $f says" >> "$work/$2/differ"; }
  else
    for f in $(awk '$1 == "put" { print $2 }' "$in/plan" | sort -u); do
      cmp -s "$in/$f" "$out/stored/$(shasum -a 256 < "$in/$f" | cut -d' ' -f1)" || { differ=$((differ + 1)); echo "DIFFERS stored bytes of $f" >> "$work/$2/differ"; }
    done
  fi
  if [[ -n ${3:-} ]]; then echo "$differ differ"; return; fi
  cat "$work/$2/ran"; sort "$work/$2/same" | uniq -c | awk '{ print $2 ": " $1 ($3 == "ok" ? " answers" : " refusals") " the same" }'
  head -40 "$work/$2/differ"; echo "$n cases, $differ differ"
}
fits() { # KIND WANT GOT: word for word, but where the package file alone was judged, and where a store says more after ok
  cmp -s "$2" "$3" && return
  [[ $1 != store || $(cat "$2") != ok || $(head -1 "$3") != ok ]] || return 0
  [[ $1 = lock && $(head -c 3 "$2") == ok && $(wc -c < "$2" | tr -d ' ') == 2 && $(head -1 "$3") == ok ]]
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
