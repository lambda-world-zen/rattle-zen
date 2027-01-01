#!/bin/bash
# The editor follows gaucho.syntax, which says what forms of syntax a project's files may use: bash syntax.sh SERVER [ARGUMENTS]
# One line per step, exit 0 only when every step holds.
set -euo pipefail; export LC_ALL=C LANG=C
examples=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho-lsp-syntax.XXXXXX")" && pwd -P); made=$examples # read through no link
source "$(dirname "${BASH_SOURCE[0]}")/editor.sh" "$@"
trap '[[ -z $server ]] || kill "$server" 2>/dev/null || true; rm -rf "$work" "$made"' EXIT
mkdir -p "$examples"/{yes,no}/parts
half=$'export (half)\n\nhalf : Nat -> Nat\nhalf n = if n < 2 then { 0 } else { 1 + half (n - 2) }\n'
app=$'import parts.half (half)\nimport "note.txt" as note : Text\n\nmain : Unit ->{Console} Unit\nmain = { let (a, b) = (half 6, note); print (showNat a ++ b) }\n'
for p in yes no; do printf %s "$half" > "$examples/$p/parts/half.gh"; printf %s "$app" > "$examples/$p/app.gh"; printf 'a note' > "$examples/$p/note.txt"; done
echo 'syntax braces, tuples' > "$examples/yes/gaucho.syntax"; echo 'syntax tuples, no-braces' > "$examples/no/gaucho.syntax"
send '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}'; answer 1
start yes/app.gh; said yes/app.gh; step "a project that allows braces and tuples: its program checks clean" clean "$M"
start yes/parts/half.gh; said yes/parts/half.gh; step "and so does its module in a folder below" clean "$M"
start no/app.gh; said no/app.gh; step "a project that refuses braces: the program is told who refused" only "$M" "in gaucho.syntax: syntax no-braces"
start no/parts/half.gh; said no/parts/half.gh; step "and its module at the line of the braces" one "$M" 3 "in gaucho.syntax: syntax no-braces"; said no/app.gh # checked again with its module
echo 'syntax tuples, braces' > "$examples/no/gaucho.syntax"; edit no/app.gh "$app"; said no/app.gh; step "gaucho.syntax saved with braces allowed: seen at the next change" clean "$M"
edit no/app.gh $'syntax no-braces\n'"$app"; said no/app.gh; step "a file that refuses them for itself" one "$M" 5 "at the top of this file: syntax no-braces"
start yes/gaucho.syntax; said yes/gaucho.syntax; step "gaucho.syntax itself, opened, checks clean" clean "$M"; said yes/app.gh; said yes/parts/half.gh
edit yes/gaucho.syntax $'syntax tuples\n'; said yes/gaucho.syntax; d=$M; heard; a=$M; heard
step "changed there, not saved: the open files below it are checked again" eval 'clean "$d" && grep -qF "syntax braces" <<< "$a" && grep -qF "syntax braces" <<< "$M"'
edit yes/gaucho.syntax $'syntax tuples, curls\n'; said yes/gaucho.syntax; step "a form there is not: marked in gaucho.syntax" one "$M" 0 "there is no form of syntax called curls"
said yes/app.gh; step "and named in the program" one "$M" 0 "gaucho.syntax:1:16: there is no form of syntax called curls"
send '{"jsonrpc":"2.0","id":9,"method":"shutdown"}'; answer 9; send '{"jsonrpc":"2.0","method":"exit"}'
[[ -z $silent ]] || kill "$server" 2>/dev/null || true; rc=0; wait "$server" || rc=$?; server=; M="exit $rc"; step "exit 0 after shutdown" test "$rc" == 0
exit $bad
