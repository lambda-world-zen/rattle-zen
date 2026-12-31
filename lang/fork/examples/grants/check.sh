#!/bin/bash
# Lent folders and one lent program, on an Apple silicon Mac; with nothing lent a program touches nothing.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); lang=$(cd "$here/../../.." && pwd); app=$lang/examples/modules
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT; mkdir "$work/out"; bad=0
"$lang/gaucho" check "$app/build.gh" >"$work/log" 2>&1 || { cat "$work/log"; exit 1; }
"$lang/gaucho" run "$app/build.gh" --files "$app/sources" "$work/out" >"$work/said" && sort "$work/said" | diff -u <(sort "$app/build.out") - \
  && [[ $(cat "$work/out/good.calc.out") = 42 ]] && echo 'reads one lent folder and writes the other' || bad=1
[[ $("$lang/gaucho" run "$app/build.gh") = 'no folders were lent' ]] && echo 'nothing lent, nothing read' || bad=1
[[ $("$lang/gaucho" run "$here/program.gh" --program /bin/echo) = '0: hello there' ]] && echo 'runs the program it was lent' || bad=1
[[ $("$lang/gaucho" run "$here/program.gh") = 'no program was lent' ]] && echo 'nothing lent, nothing run' || bad=1
"$lang/gaucho" run "$here/ungranted.gh" --program /bin/echo >"$work/said" 2>"$work/err"
[[ $? = 1 && ! -s $work/said ]] && grep -q "$(cat "$here/ungranted.out")" "$work/err" && echo 'a use its type does not admit is refused' || { cat "$work/err"; bad=1; }
exit $bad
