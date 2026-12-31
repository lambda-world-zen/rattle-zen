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
