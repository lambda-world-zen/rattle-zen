#!/bin/bash
# Every name the compiler gives a program that neither writes nor imports it, beside names.want:
#   bash gaucho/tools/refusals/names.sh [RELEASE_DIRECTORY]
# A new way to touch the machine, such as one that reads the environment, needs such a name, so it cannot come without a
# line of names.want that a person sees in review. A library function is made of these names and needs no line. Every word
# in the sources of the compiler, the library and the runtime is asked for, and every name of types/primitives.gh. The
# runtime's own, rawPeek and rawByte among them, must stay unknown. A compiler with one more name must be noticed.
set -euo pipefail
[[ $(uname -sm) == 'Darwin arm64' ]] || { echo 'needs an Apple silicon Mac'; exit 76; }
here=$(cd "$(dirname "$0")" && pwd -P); gaucho=$(cd "$here/../.." && pwd -P); root=$(cd "$gaucho/.." && pwd -P); export LC_ALL=C
release=${1:-/Volumes/TB4/zen-seed/candidate-838259b}; [[ -d $release ]] || { echo "no frozen seed at $release"; exit 76; }
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/names.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT; parts=6
staged() { mkdir "$work/$1"; cp -R "$gaucho/compiler"/{syntax,types,core} "$gaucho/std" "$gaucho/store" "$work/$1/"; cp "$here/names.gh" "$work/$1/main.gh"; }
build() { bash "$root/seed/build.sh" "$release" "$work/$1/main.gh" "$work/$1/program" > "$work/$1/log" 2>&1 || { echo "FAIL $1 does not build"; grep -v '^note:' "$work/$1/log" | tail -20; return 1; }; }
staged right; staged wrong
# The names of fixed widths are put together from pieces, so the table prints them itself.
printf 'import syntax.tree (List(..))\nimport types.primitives (primitiveNames)\n\nall : List Text -> Text\nall names = match names with\n  | Nil -> ""\n  | Cons n rest -> n ++ "\\n" ++ all rest\n\nmain : Unit ->{Console} Unit\nmain = print (all primitiveNames)\n' > "$work/table.gh"
mkdir "$work/table"; cp -R "$gaucho/compiler"/{syntax,types} "$gaucho/std" "$work/table/"; mv "$work/table.gh" "$work/table/main.gh"
sed -i '' 's/^  | "showNat" -> match newMeta state with/  | "readSetting" | "showNat" -> match newMeta state with/' "$work/wrong/types/grants.gh"
! cmp -s "$work/right/types/grants.gh" "$work/wrong/types/grants.gh" || { echo 'FAIL the wrong compiler: nothing was changed'; exit 1; }
build right & a=$!; build wrong & b=$!; build table & c=$!; wait $a && wait $b && wait $c || exit 1
"$work/table/program" > "$work/made"; [[ $(wc -l < "$work/made") -gt 100 ]] || { echo 'FAIL the table of primitives is not there'; exit 1; }
words() { { grep -ohE '[a-z][A-Za-z0-9_]*' -r --include='*.gh' "$work/$1"/{syntax,types,core,std} "$gaucho/runtime" "$gaucho/compiler/arm64"; cat "$work/made"; } | grep . | grep -vxE 'main|hostNeeded|asked' | sort -u; }
ask() { # COPY WORDS OUT
  local p pids=() ok=0; split -l $(($(wc -l < "$2") / parts + 1)) "$2" "$work/$1/part."
  for p in "$work/$1"/part.*; do
    mkdir -p "$p.d/in/library" "$p.d/out"; cp "$gaucho/std"/{prelude,concurrent,host,integers,text}.gh "$p.d/in/library/"; mv "$p" "$p.d/in/words"
    env -i /usr/bin/perl -e 'alarm 600; exec @ARGV' "$work/$1/program" "$p.d/in" "$p.d/out" > "$p.d/said" 2>&1 & pids+=($!)
  done
  for p in "${pids[@]}"; do wait "$p" || ok=1; done
  [[ $ok == 0 && $(cat "$work/$1"/part.*.d/said | sort -u) == asked ]] || { echo "FAIL $1 stopped: $(cat "$work/$1"/part.*.d/said | sort -u | head -3)"; return 1; }
  # A name that is given is written alone, also when this small use of it is refused, as an ambiguous one is.
  cat "$work/$1"/part.*.d/out/names | sed -E 's/: expected .*/ (a word of the language)/; s/: .* is reserved.*/ (reserved)/; s/: .* would start another program.*/ (refused, it would start another program)/; s/: .*//' | sort > "$3"
}
words right > "$work/words"; bad=0
for n in rawPeek rawByte rawArgument; do grep -qx "$n" "$work/words" || { echo "FAIL $n is no word of the runtime any more: name another"; bad=1; }; done
ask right "$work/words" "$work/names"
if diff "$here/names.want" "$work/names" > "$work/diff"; then echo "$(wc -l < "$work/words" | tr -d ' ') words asked for, $(wc -l < "$work/names" | tr -d ' ') names given, each on the list"
else echo 'FAIL the names a program can use are not those of names.want (> is new, < is gone):'; cat "$work/diff"; bad=1; fi
if grep -E '^raw' "$work/names"; then echo "FAIL a program can use the runtime's own names"; bad=1; else echo "$(grep -c '^raw' "$work/words") names of the runtime that begin with raw: all unknown to a program"; fi
# The wrong compiler is asked for the listed names and its new one.
{ sed 's/ (.*//' "$work/names"; echo readSetting; } | sort -u > "$work/few"; ask wrong "$work/few" "$work/wrong.names"
if [[ $(diff "$work/names" "$work/wrong.names" || true) == *$'\n> readSetting' ]]; then echo 'one more name is noticed: readSetting'; else echo 'FAIL one more name was not noticed'; bad=1; fi
[[ $bad == 0 ]] && echo "all as expected in $SECONDS s"; exit $bad
