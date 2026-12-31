#!/bin/bash
# main.gh, stage one, built by the frozen 838259b seed, beside the seed's own check command: what each prints for the
# readable cases, for programs in several files, for the capture cases and for the compiler's own source must be the
# same bytes. On the Mini: bash stage.sh [RELEASE_DIRECTORY] [PROGRAM already built].
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../../.." && pwd)
release=${1:-/Volumes/TB4/zen-seed/candidate-838259b}; export LC_ALL=C
[[ -d $release ]] || { echo "no frozen seed at $release"; exit 76; }
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/stage-check.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT
lang=$release/release/lang; seed=$release/release/native/rattle-aarch64-macos/rattle
stage=${2:-$work/stage}
[[ -x $stage ]] || bash "$root/seed/build.sh" "$release" "$root/gaucho/compiler/main.gh" "$stage" > "$work/log" 2>&1 || { tail -40 "$work/log"; exit 1; }
echo "built in $SECONDS s"
mkdir "$work/library"
cp "$lang/std/typeclass/prelude.rz" "$work/library/prelude.gh"; cp "$lang/std/typeclass/concurrent.rz" "$work/library/concurrent.gh"
cp "$lang/std/host/host.gh" "$lang/std/integers/integers.gh" "$lang/std/text/text.gh" "$work/library/"
# The seed reads these with a second, smaller language of its own, or offers fills for a hole; stage one has one language.
apart="hello.gh subset-signed.gh subset-null.gh subset-null-unsigned.gh refusals/hole.gh"
one() { # FOLDER PROGRAM: both commands on one program of a folder, and whether they say the same
  local d; d=$(mktemp -d "$work/one.XXXXXX"); mkdir "$d/out"; cp -R "$1" "$d/in"; cp -R "$work/library" "$d/in/library"
  printf 'core %s\n' "$2" > "$d/in/job"
  (cd "$d/in" && "$seed" check "$2") 2>&1 | sed -E "s#$release/release/native/rattle-aarch64-macos/library/gaucho/(prelude|concurrent).rz#library/\1.gh#; s#$release/release/native/rattle-aarch64-macos/library/gaucho/#library/#" > "$d/seed" || true
  env -i /usr/bin/perl -e 'alarm 100; exec @ARGV' "$stage" "$d/in" "$d/out" > "$d/stage" 2>&1 || true
  if cmp -s "$d/seed" "$d/stage"; then echo "same $(cat "$d/out/verdict") $2$([[ ! -f $d/out/core ]] || echo ", core $(wc -c < "$d/out/core") bytes")" | tr -s ' '
  elif [[ " $apart " == *" $2 "* ]]; then echo "apart $(cat "$d/out/verdict") $2"
  else echo "DIFFERS $2"; diff "$d/seed" "$d/stage" | head -12; fi
  rm -rf "$d"
}
list=$work/list; : > "$list"
for f in "$root"/tools/gaucho-check/cases/*.gh "$root"/lang/compiler/capture/*.rz "$root"/lang/compiler/core/examples/*.*z "$root"/lang/compiler/core/examples/*.gh "$root"/lang/examples/*.gh "$root"/lang/std/typeclass/examples/*.* "$root"/tools/gaucho-error-order/*.rz "$root"/tools/gaucho-tail-args/*.rz "$root"/tools/gaucho-loop-captures/*.rz "$root"/tools/gaucho-slots/*.gh "$root"/tools/gaucho-result-lower/*.gh "$root"/tools/gaucho-value-shapes/*.gh; do
  case $f in *.gh | *.rz) [[ -f $f ]] || continue;; *) continue;; esac
  # The seed's command takes only the ending .gh.
  mkdir -p "$work/flat"; n=$(basename "${f%.*}"); [[ ! -e $work/flat/$n.gh ]] || n=$(basename "$(dirname "$f")")-$n; cp "$f" "$work/flat/$n.gh"; echo "$work/flat $n.gh" >> "$list"
done
sort -u "$list" -o "$list"
(cd "$root/lang/examples/modules"; for f in *.gh refusals/*.gh; do [[ -f $f ]] && echo "$root/lang/examples/modules $f"; done) >> "$list" || true
mkdir "$work/self"; cp -R "$root"/gaucho/compiler/{main.gh,core,types,syntax,arm64,macho} "$root/gaucho/std" "$work/self/"; echo "$work/self main.gh" >> "$list"
said=$work/said; mkdir "$said"; n=0
while read -r folder file; do
  one "$folder" "$file" > "$said/$n" & n=$((n + 1)); ((n % 6)) || wait
done < "$list"; wait
for f in "$said"/*; do if grep -q ^DIFFERS "$f"; then cat "$f"; fi; done
of() { cat "$said"/* | grep -c "^$1" || true; }
echo "$(of same) of $((n - $(of apart))) the same: $(of 'same ok') accepted, $(of 'same refused') refused; $(of apart) apart: $(cat "$said"/* | grep ^apart | sort | cut -c7- | tr '\n' ';')"
grep -h 'main.gh' "$said"/* || true
echo "$SECONDS s"; [[ $(of DIFFERS) == 0 ]]
