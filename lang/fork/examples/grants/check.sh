#!/bin/bash
# Lent folders, on an Apple silicon Mac; with nothing lent a program touches nothing, and no program is lent another
# program to run: one that asks is refused when it is checked.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); lang=$(cd "$here/../../.." && pwd); app=$lang/examples/modules
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT; mkdir "$work/out" "$work/in"; bad=0
"$lang/gaucho" check "$app/build.gh" >"$work/log" 2>&1 || { cat "$work/log"; exit 1; }
"$lang/gaucho" run "$app/build.gh" --files "$app/sources" "$work/out" >"$work/said" && sort "$work/said" | diff -u <(sort "$app/build.out") - \
  && [[ $(cat "$work/out/good.calc.out") = 42 ]] && echo 'reads one lent folder and writes the other' || bad=1
[[ $("$lang/gaucho" run "$app/build.gh") = 'no folders were lent' ]] && echo 'nothing lent, nothing read' || bad=1
printf 'a note' > "$work/in/note.txt"
[[ $("$lang/gaucho" run "$here/program.gh" --files "$work/in" "$work/out") = 'a note' ]] && echo 'reads the file it was lent' || bad=1
[[ $("$lang/gaucho" run "$here/program.gh") = 'no folders were lent' ]] && echo 'nothing lent, no file read' || bad=1
"$lang/gaucho" run "$here/ungranted.gh" --files "$work/in" "$work/out" >"$work/said" 2>"$work/err"
[[ $? = 1 && ! -s $work/said ]] && grep -qF "$(cat "$here/ungranted.out")" "$work/err" && echo 'a use its type does not admit is refused' || { cat "$work/err"; bad=1; }
for verb in check run build; do
  "$lang/gaucho" $verb "$here/starts.gh" >"$work/said" 2>"$work/err"
  [[ $? != 0 && ! -s $work/said ]] && grep -qF "$(cat "$here/starts.out")" "$work/err" && echo "a program that asks to start another is refused by $verb" || { cat "$work/err"; bad=1; }
done
"$lang/gaucho" run "$here/program.gh" --program /bin/echo >"$work/said" 2>"$work/err"
[[ $? != 0 && ! -s $work/said ]] && grep -q 'starts no other program' "$work/err" && echo 'the command lends no program' || { cat "$work/err"; bad=1; }
exit $bad
