#!/bin/bash
# main.gh, stage one, built by the frozen 838259b seed, beside what the seed's own check command said, saved once with the
# programs (tools/gaucho-rust-answers/stage): what it prints for the readable cases, for programs in several files, for the
# capture cases and for the compiler's own source of that day must be the same bytes. A compiler made wrong must be
# noticed. On a Mac that keeps the seed: bash stage.sh [RELEASE_DIRECTORY] [PROGRAM already built].
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../../.." && pwd)
release=${1:-/Volumes/TB4/zen-seed/candidate-838259b}; export LC_ALL=C
[[ -d $release ]] || { echo "no frozen seed at $release"; exit 76; }
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/stage-check.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT
saved=$work/saved; mkdir "$saved"; xz -dc "$root/tools/gaucho-rust-answers/stage/programs.tar.xz" | tar -xpf - -C "$saved"
stage=${2:-$work/stage}
build() { bash "$root/seed/build.sh" "$release" "$1" "$2" > "$2.log" 2>&1 || { echo "FAIL $2 does not build"; grep -v '^note:' "$2.log" | tail -40; return 1; }; }
# The wrong one looks past the first case a match lacks.
mkdir "$work/wrong"; cp -R "$root"/gaucho/compiler/{main.gh,core,types,syntax,arm64,macho} "$root/gaucho/std" "$work/wrong/"
sed -i '' 's/if isIn x cons then firstAbsent rest cons all else x/if isIn x cons then firstAbsent rest cons all else firstAbsent rest cons all/' "$work/wrong/types/matrix.gh"
! cmp -s "$root/gaucho/compiler/types/matrix.gh" "$work/wrong/types/matrix.gh" || { echo 'FAIL the wrong compiler: nothing was changed'; exit 1; }
build "$work/wrong/main.gh" "$work/wrong.stage" & w=$!
[[ -x $stage ]] || build "$root/gaucho/compiler/main.gh" "$stage" || exit 1
wait $w || exit 1; echo "built in $SECONDS s"
# The seed reads these with a second, smaller language of its own, or offers fills for a hole; stage one has one language.
apart="hello.gh subset-signed.gh subset-null.gh subset-null-unsigned.gh refusals/hole.gh"
# Names of an early design that the seed still gives and nothing ever carried out. One counts as retired once
# names.want, the list of what a program is given, no longer has it: then every program here that uses it must be refused
# for that very name, whatever the seed says of it, and is counted apart. Until then both must say the same.
retired=; for n in withConfig setting withNetwork status; do awk -v n="$n" '$1 == n {found = 1} END {exit !found}' "$root/gaucho/tools/refusals/names.want" || retired+=" $n"; done
# The two types those names lent are gone once types/datatypes.gh has them no longer: a program that writes one in a
# signature is refused for the type, before its names are looked at.
types=; for n in Config Network; do grep -q "\"$n\"" "$root/gaucho/compiler/types/datatypes.gh" || types+=" $n"; done
uses() { # PROGRAM: the retired names it uses and does not define itself, comments and texts left out
  local n; for n in $retired; do sed -E 's/"([^"\\]|\\.)*"//g; s/--.*//' "$1" | awk -v n="$n" '$0 ~ "^" n "[ \t]" {own = 1} {gsub(/[^A-Za-z0-9_]/, " "); for (i = 1; i <= NF; i++) if ($i == n) used = 1} END {exit !(used && !own)}' && printf '%s ' "$n"; done; true
}
one() { # COMPILER FOLDER PROGRAM NUMBER: what it says of one program, and whether the seed said the same
  local d n old name=; d=$(mktemp -d "$work/one.XXXXXX"); mkdir "$d/out"; cp -R "$saved/$2" "$d/in"; cp -R "$saved/library" "$d/in/library"; cp "$saved/said/$4" "$d/seed"
  printf 'core %s\n' "$3" > "$d/in/job"
  env -i /usr/bin/perl -e 'alarm 100; exec @ARGV' "$1" "$d/in" "$d/out" > "$d/stage" 2>&1 || true
  old=$(uses "$saved/$2/$3"); for n in $old; do if grep -qE "unknown name $n\$" "$d/stage"; then name="name $n"; fi; done
  for n in $types; do if [[ -n $old ]] && grep -qE "unknown type $n\$" "$d/stage"; then name="type $n, beside ${old% }"; fi; done
  if [[ -n $old && -n $name && $(cat "$d/out/verdict") == refused ]] && ! grep -qE 'unknown (name|type)' "$d/seed"; then echo "retired $3: unknown $name; the seed: $(grep -m1 . "$d/seed" | cut -c1-100)"
  elif [[ -n $old ]]; then echo "DIFFERS $3 uses ${old% }, which no program is given any more, and is not refused for it"; head -4 "$d/stage"
  elif cmp -s "$d/seed" "$d/stage"; then echo "same $(cat "$d/out/verdict") $3$([[ ! -f $d/out/core ]] || echo ", core $(wc -c < "$d/out/core") bytes")" | tr -s ' '
  elif [[ " $apart " == *" $3 "* ]]; then echo "apart $(cat "$d/out/verdict") $3"
  else echo "DIFFERS $3"; diff "$d/seed" "$d/stage" | head -12; fi
  rm -rf "$d"
}
all() { # COMPILER FOLDER: every saved program, six at a time, a file of said for each
  local i=0; mkdir "$2"
  while read -r folder file; do one "$1" "$folder" "$file" $i > "$2/$i" & i=$((i + 1)); ((i % 6)) || wait; done < "$saved/list"; wait
}
said=$work/said; all "$stage" "$said"; n=$(ls "$said" | wc -l | tr -d ' ')
[[ $n == "$(wc -l < "$saved/list" | tr -d ' ')" && $n -gt 40 ]] || { echo "FAIL $n programs answered"; exit 1; }
for f in "$said"/*; do if grep -q ^DIFFERS "$f"; then cat "$f"; fi; done
of() { cat "$said"/* | grep -c "^$1" || true; }
for r in $retired; do grep -qhE "^retired .*: unknown (name $r;|type [A-Za-z]+, beside ([A-Za-z]+ )*$r[ ;])" "$said"/* || echo "DIFFERS no program here was refused for $r" | tee "$said/none-$r"; done
if [[ -n $retired ]]; then echo "$(of retired) programs use a name that is gone ($(echo $retired)), each refused for it and not compared:"; cat "$said"/* | grep '^retired' | sort | sed 's/^retired/ /'; fi
echo "$(of same) of $((n - $(of apart) - $(of retired))) the same: $(of 'same ok') accepted, $(of 'same refused') refused; $(of apart) apart: $(cat "$said"/* | grep ^apart | sort | cut -c7- | tr '\n' ';')"
grep -h 'main.gh' "$said"/* || true
bad=0; [[ $(of DIFFERS) == 0 ]] || bad=1
all "$work/wrong.stage" "$work/wrong.said"; w=$(cat "$work/wrong.said"/* | grep -c ^DIFFERS || true)
if [[ $w -gt $(of DIFFERS) ]]; then echo "a wrong compiler is noticed: $w programs differ"; else echo 'FAIL the wrong compiler was not noticed'; bad=1; fi
echo "$SECONDS s"; exit $bad
