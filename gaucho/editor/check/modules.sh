#!/bin/bash
# Programs of several files, and one that is lent folders, in a language server: bash modules.sh EXAMPLES SERVER [ARGUMENTS]
# EXAMPLES is lang/fork/examples. An editor that waits for each answer before it goes on, over two pipes, with no Python.
# One line per step, exit 0 only when every step holds.
set -euo pipefail; export LC_ALL=C LANG=C
examples=$(cd "$1" && pwd -P); shift # the server reads no file through a link
source "$(dirname "${BASH_SOURCE[0]}")/editor.sh" "$@"

send '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}'; answer 1
send '{"jsonrpc":"2.0","method":"initialized","params":{}}'
ok=modules/ok.gh; lib=modules/lib/box.gh; box=$(cat "$examples/$lib"; echo .); box=${box%.}
start $ok; said $ok; step "a program that imports a module checks clean" clean "$M"
start $lib; said $lib; d=$M; said $ok; step "the module itself, which has no main, checks clean, and its program again" eval 'clean "$d" && clean "$M"'
t=${box//area)/size)}; t=${t//area :/size :}; edit $lib "${t//area s/size s}"; said $lib; d=$M; said $ok
step "a name renamed in the module, not saved: the program that imports it is told where" eval 'clean "$d" && one "$M" 0 "lib.box does not export area"'
edit $lib "${box//n \* n/n * \"n\"}"; said $lib; d=$M; said $ok
step "a mistake in the module: at its place there, at the import in the program" eval 'one "$d" 19 "" && one "$M" 0 "lib/box.gh:20:"'
send "{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/didClose\",\"params\":{\"textDocument\":{\"uri\":\"$(uri $lib)\"}}}"; said $ok
step "the module closed unsaved: the program reads it from the disk again" clean "$M"
start modules/lib/mistake.gh; said modules/lib/mistake.gh; step "a module that imports another finds it from the program's folder" one "$M" 5 "what mistaken promises and what it gives do not fit: Text and Nat"
step "the whole wrong word is marked, not its first letter" grep -qF '"start":{"line":5,"character":13},"end":{"line":5,"character":17}' <<< "$M"
start modules/missing-file.gh; said modules/missing-file.gh; step "an import of a file that is not there" only "$M" "there is no readable file"
start modules/leaks-in.gh; said modules/leaks-in.gh; step "a name of the program is unknown to its module" only "$M" "lib/leaky.gh:"
hole=$'import lib.box (Box, box, open as opened)\nmain : Unit ->{Console} Unit\nmain = print (opened ?b)\n'
start modules/hole.gh "$hole"; said modules/hole.gh; step "a hole of a module's type is reported at its place" one "$M" 2 "?b : Box"
ask() { send "{\"jsonrpc\":\"2.0\",\"id\":$1,\"method\":\"textDocument/completion\",\"params\":{\"textDocument\":{\"uri\":\"$(uri "$2")\"},\"position\":{\"line\":$3,\"character\":$4}}}"; answer "$1"; }
ask 2 modules/hole.gh 2 21; l=$(labels); step "fills asked there use the names the program imported" eval '[[ $l == *"\"label\":\"box 0\""* && $l != *lib.* && $l != *od1_* ]]'
start $lib "${box/$'open b = match b with\n  | Box n -> n'/open b = ?n}"; said $lib; step "a hole inside the module itself is reported there" one "$M" 11 "?n : Nat"
ask 3 $lib 11 9; l=$(labels); step "and filled with the module's own names" eval '[[ -n $l && $l != *od1_* ]]'
start modules/shelf.gh $'import std.fold (length)\nimport std.list (List(..))\n\nmain : Unit ->{Console} Unit\nmain = print (showNat (length [1, 2, 3]))\n'
said modules/shelf.gh; step "a program that imports the library's own modules checks clean" clean "$M"
edit modules/shelf.gh $'import std.nothing (length)\n\nmain : Unit ->{Console} Unit\nmain = print "a"\n'; said modules/shelf.gh; step "a module the library has not" one "$M" 0 "no module std.nothing"
start grants/program.gh; said grants/program.gh; step "a program that is lent folders and a program checks clean" clean "$M"
start grants/ungranted.gh; said grants/ungranted.gh; words=$(sed 's/.*"message":"//; s/"[,}].*//; s/\\"/"/g; s/\\n.*//' <<< "$M") # the sentence, without its hint
step "one that does not say so is refused as gaucho check refuses it" eval '[[ $(marks "$M") == 1 && -n $words ]] && grep -qF -- "$words" "$examples/grants/ungranted.out"'
send '{"jsonrpc":"2.0","id":9,"method":"shutdown"}'; answer 9; send '{"jsonrpc":"2.0","method":"exit"}'
[[ -z $silent ]] || kill "$server" 2>/dev/null || true; rc=0; wait "$server" || rc=$?; server=; M="exit $rc"; step "exit 0 after shutdown" test "$rc" == 0
exit $bad
