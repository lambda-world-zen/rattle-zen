#!/bin/bash
# Programs in several files on an Apple silicon Mac: ok.gh runs, every other one is refused at its place.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); lang=$here/../../..; bad=0
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
cd "$here"
# The first call may install the compiler, which it reports.
"$lang/gaucho" check ok.gh >"$work/out" 2>&1 || { cat "$work/out"; exit 1; }
for f in *.gh; do
  "$lang/gaucho" run "$f" >"$work/out" 2>"$work/err"; code=$?
  if [[ $f = ok.gh ]]; then
    { [[ $code = 0 ]] && diff -u ok.out "$work/out"; } || { cat "$work/err"; bad=1; continue; }
  else
    # The saved refusal says FILE:LINE:COLUMN MESSAGE, the command FILE:LINE: MESSAGE.
    want=$(head -1 "${f%.gh}.out" | sed -E 's/^([^ :]+:[0-9]+):[0-9]+ /\1: /')
    [[ $code = 1 && ! -s $work/out && $(head -1 "$work/err") = "$want"* ]] || { echo "$f: wanted $want"; cat "$work/err"; bad=1; continue; }
  fi
  echo "$f as expected"
done
# Half a million numbers in one sum: the front end takes them in 512 KiB of stack.
"$lang/gaucho" build "$lang/examples/modules/main.gh" -o "$work/front" >"$work/err" 2>&1 || cat "$work/err"
(ulimit -s 512; "$work/front") >"$work/out" && diff -u "$lang/examples/modules/main.out" "$work/out" && echo 'the small front end in six files, exact in 512 KiB of stack' || bad=1
exit $bad
