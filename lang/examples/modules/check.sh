#!/bin/bash
# On an Apple silicon Mac, the gaucho command finds a program's modules from the program's own folder, wherever
# it is run from, and names each file in its refusals: every program here is run by its bare name from its
# folder, by a relative path from the checkout and by its full path from an unrelated folder.
# Each refusals/NAME.out is what the command says from inside refusals/; the other two say the same with the path.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd -P); lang=$(cd "$here/../.." && pwd -P); repo=$(dirname "$lang"); bad=0
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
elsewhere=$work/elsewhere; mkdir "$elsewhere"
# The first call may install the compiler, which it reports.
"$lang/gaucho" check "$here/main.gh" >"$work/out" 2>&1 || { cat "$work/out"; exit 1; }
for want in "$here"/refusals/*.out; do
  name=$(basename "${want%.out}").gh
  for way in folder checkout elsewhere; do
    case $way in
      folder) at=$here/refusals; file=$name; prefix= ;;
      checkout) at=$repo; file=lang/examples/modules/refusals/$name; prefix=lang/examples/modules/refusals/ ;;
      elsewhere) at=$elsewhere; file=$here/refusals/$name; prefix=$here/refusals/ ;;
    esac
    (cd "$at" && "$lang/gaucho" run "$file") >"$work/out" 2>"$work/said"; code=$?
    # What the compiler's search for a hole's filling found is its own, and not always the same; it is left out.
    grep -v -e '^  fill ' -e '^  (' "$work/said" >"$work/err"
    # Every line that starts with a file of the program starts with it from where the command ran.
    awk -v p="$prefix" '/^[^ ]+\.gh:[0-9]+:/{print p $0; next} {print}' "$want" | grep -v -e '^  fill ' -e '^  (' >"$work/want"
    if [[ $code = 1 && ! -s $work/out ]] && diff -u "$work/want" "$work/err"; then
      echo "$name from the $way: refused as expected"
    else
      echo "$name from the $way: exit $code"; cat "$work/out"; bad=1
    fi
  done
done
# The front end in six files, run by its full path from a folder that has none of them.
(cd "$elsewhere" && "$lang/gaucho" run "$here/main.gh") >"$work/out" 2>"$work/err" \
  && diff -u "$here/main.out" "$work/out" && echo 'main.gh from elsewhere: exact' || { cat "$work/err"; bad=1; }
mkdir "$work/written"
(cd "$elsewhere" && "$lang/gaucho" run "$here/build.gh" --files "$here/sources" "$work/written") >"$work/out" 2>"$work/err" \
  && diff -u "$here/build.out" "$work/out" && echo 'build.gh from elsewhere: exact' || { cat "$work/err"; bad=1; }
exit $bad
