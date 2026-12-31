#!/bin/bash
# Instance lookups across 512 constructors, parents declared last, one missing, one twice. make.gh (Gaucho) writes the
# programs; the gaucho command checks each. On a Mac: bash check.sh
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); gaucho=$here/../../../gaucho
work=$(mktemp -d "${TMPDIR:-/tmp}/instance-index.XXXXXX"); trap 'rm -rf "$work"' EXIT; mkdir "$work/in" "$work/out"
"$gaucho" run "$here/make.gh" --files "$work/in" "$work/out" || { echo "FAIL make.gh did not run"; exit 1; }
bad=0
verdict() { # FILE WANT: ok, or words the refusal must contain
  local got=ok; ( cd "$work/out" && /usr/bin/perl -e 'alarm 30; exec @ARGV' "$gaucho" check "$1" ) > "$work/said" 2>&1 || got=refused
  if [[ $2 == ok ]]; then [[ $got == ok ]]; else [[ $got == refused ]] && grep -qF "$2" "$work/said"; fi \
    && echo "ok    $1: $2" || { echo "WRONG $1: $got, wanted $2: $(head -c 300 "$work/said")"; bad=1; }
}
verdict parents-last.gh ok
verdict two-missing.gh 'instance Child Box0 needs an instance Parent Box0 first'
verdict twice.gh 'instance Parent Box511 is defined twice'
[[ $bad == 0 ]] && echo 'all as expected'
exit $bad
