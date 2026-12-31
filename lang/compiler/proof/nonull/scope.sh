#!/bin/bash
# Cross-check the Gaucho coverage report against the actual terms sent to
# Rattle. Ignore comments, witness types and the proof of the entry point.
set -euo pipefail
export LC_ALL=C
here=$(cd "$(dirname "$0")" && pwd)
work=${1:?work directory}
sed -n 's/^apply \([a-zA-Z]*\) vs = .*/\1/p' "$here/specs/Lib.antt" | sort -u >"$work/ops"
sed -n '/^primitive name =/,$s/^  | "\([a-zA-Z]*\)" -> Ok .*/\1/p' "$here/values.gh" | sort -u >"$work/accepted"
[[ -s $work/ops ]]
diff -u "$work/ops" "$work/accepted"
# Require all model term constructors, including forms absent from a given run.
awk '/^  pub data Tm :/ {inside=1; next} inside && !NF {exit} inside {print $1}' "$here/specs/Lib.antt" | sort >"$work/forms"
sed -n '/^form name =/,/^$/s/^  | "\([a-zA-Z]*\)" -> Ok "[A-Za-z][A-Za-z]*"$/\1/p' "$here/scope.gh" | sort >"$work/mapped"
[[ -s $work/forms ]]
diff -u "$work/forms" "$work/mapped"

if [[ ${2:-} == --standalone ]]; then
  # The native translator runs on the Mini. Here on Linux require the exact
  # linked inputs it covered, even if an example was added or removed.
  cd "$here/../../../.."
  bash "$here/export.sh" "$work/export" >&2
  std=lang/std/typeclass
  for file in lang/examples/hello.rz "$std"/examples/*.rz lang/compiler/core/examples/*.rz lang/compiler/proof/nonull/programs/*.rz; do
    "$work/export" "$std/prelude.rz" "$std/concurrent.rz" "$file" >"$work/core.json"
    sha256sum <"$work/core.json" | awk -v file="$file" '{print $1 "  " file}'
  done >"$work/cores.sha256"
  diff -u "$here/approved/cores.sha256" "$work/cores.sha256"
  rc=0
  "$work/export" "$std/prelude.rz" "$std/concurrent.rz" lang/examples/concurrent.rz >"$work/out" 2>"$work/error" || rc=$?
  [[ $rc == 1 && ! -s $work/out && $(cat "$work/error") == 'Error: "Io outside sequential proof"' ]]
  echo 'pass  model forms, primitives, linked examples and Io exclusion'
  exit 0
fi

awk '
  NR == FNR { op[$1] = 1; next }
  /^g[0-9]+ = / {
    sub(/^g[0-9]+ = /, "")
    gsub(/[()0-9]/, " ")
    for (i=1;i<=NF;i++) {
      x=$i
      if (x=="prim") {
        i++
        if (!($i in op)) exit 1
        print "primitive", $i
        form="Prim"
      } else if (x=="var") form="Local"
      else if (x=="glob") form="Global"
      else if (x~/^(unit|lit|text)$/) form="Lit"
      else if (x~/^(yes|no|make)$/) form="Make"
      else if (x=="lam") form="Lam"
      else if (x=="app") form="Call"
      else if (x=="tlet") form="Let"
      else if (x~/^(tcase|tif)$/) form="Case"
      else if (x~/^(tfn|tunit|tnat|ttext|tbool|tdat|tnil|tcons|adflt|anil|arm|skip)$/) continue
      else exit 1
      print "form", form
    }
  }
' "$work/ops" "$work/terms" | sort -u >"$work/observed"
[[ -s $work/observed ]]
diff -u "$work/observed" "$work/seen"
