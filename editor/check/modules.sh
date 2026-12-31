#!/bin/bash
# Programs of several files, and one that is lent folders, in a language server: bash modules.sh EXAMPLES SERVER [ARGUMENTS]
# EXAMPLES is lang/fork/examples. An editor that waits for each answer before it goes on, over two pipes, with no Python.
# One line per step, exit 0 only when every step holds.
set -euo pipefail; export LC_ALL=C LANG=C
examples=$(cd "$1" && pwd -P); shift # the server reads no file through a link
work=$(mktemp -d "${TMPDIR:-/tmp}/gaucho-lsp-modules.XXXXXX"); server=; trap '[[ -z $server ]] || kill "$server" 2>/dev/null || true; rm -rf "$work"' EXIT
mkfifo "$work/to" "$work/from"
env -i perl -e 'alarm 600; exec @ARGV' "$@" < "$work/to" > "$work/from" 2> "$work/err" & server=$!
exec 3> "$work/to" 4< "$work/from"
trap '' PIPE; silent=
send() { [[ -n $silent ]] || printf 'Content-Length: %d\r\n\r\n%s' "${#1}" "$1" >&3 2>/dev/null || silent=1; }
heard() { # The next message in M. A server that ended, or says nothing for 30 seconds, is not waited for again.
  local h n=; M=; [[ -z $silent ]] || return 1
  while IFS= read -r -t 30 h <&4; do h=${h%$'\r'}; case $h in Content-Length:*) n=${h#*: };; '') [[ -z $n ]] || break;; esac; done
  [[ -z $n ]] || IFS= read -r -d '' -t 30 -n "$n" M <&4 || true
  [[ -n $n && ${#M} == "$n" ]] || { silent=1; return 1; }
}
json() { perl -0777 -pe 's/\\/\\\\/g; s/"/\\"/g; s/\n/\\n/g; s/\t/\\t/g'; }
uri() { echo "file://${examples// /%20}/$1"; }
key() { echo "v_${1//[^a-zA-Z0-9]/_}"; }
start() { # NAME [TEXT]
  local t; if [[ $# == 2 ]]; then t=$(printf '%s' "$2" | json); else t=$(json < "$examples/$1"; echo .); t=${t%.}; fi; eval "$(key "$1")=1"
  send "{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/didOpen\",\"params\":{\"textDocument\":{\"uri\":\"$(uri "$1")\",\"languageId\":\"gaucho\",\"version\":1,\"text\":\"$t\"}}}"
}
edit() { # NAME TEXT, the whole text again
  local k; k=$(key "$1"); eval "$k=\$(($k + 1))"
  send "{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/didChange\",\"params\":{\"textDocument\":{\"uri\":\"$(uri "$1")\",\"version\":${!k}},\"contentChanges\":[{\"text\":\"$(printf '%s' "$2" | json)\"}]}}"
}
said() { # The next diagnostics of NAME in M, for its last version; other files' are passed over.
  local k; k=$(key "$1")
  while heard; do if [[ $M == *'publishDiagnostics'* && $M == *"\"uri\":\"$(uri "$1")\""* ]]; then [[ $M == *"\"version\":${!k}"[,}]* ]] || M="a late version: $M"; return; fi; done; M="no answer: $(head -c 300 "$work/err")"
}
answer() { while heard; do [[ $M != *"\"id\":$1,"* ]] || return 0; done; M='no answer'; }
bad=0; step() { local what=$1; shift; if "$@"; then echo "ok    $what"; else echo "WRONG $what"; echo "      ${M:0:600}"; bad=1; fi; }
clean() { [[ $1 != *late\ version* && $1 == *'"diagnostics":[]'* ]]; }
marks() { grep -o '"severity":' <<< "$1" | wc -l | tr -d ' '; }
one() { [[ $1 != *late\ version* && $(marks "$1") == 1 && $1 == *"\"start\":{\"line\":$2,"* ]] && grep -qF -- "$3" <<< "$1"; } # MESSAGE LINE WORDS
only() { [[ $(marks "$1") == 1 ]] && grep -qF -- "$2" <<< "$1"; }
labels() { grep -o '"label":"[^"]*"' <<< "$M" || true; }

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
start modules/lib/mistake.gh; said modules/lib/mistake.gh; step "a module that imports another finds it from the program's folder" one "$M" 5 "mistaken: expected Text, found Nat"
start modules/missing-file.gh; said modules/missing-file.gh; step "an import of a file that is not there" only "$M" "there is no readable file"
start modules/leaks-in.gh; said modules/leaks-in.gh; step "a name of the program is unknown to its module" only "$M" "lib/leaky.gh:"
hole=$'import lib.box (Box, box, open as opened)\nmain : Unit ->{Console} Unit\nmain = print (opened ?b)\n'
start modules/hole.gh "$hole"; said modules/hole.gh; step "a hole of a module's type is reported at its place" one "$M" 2 "?b : Box"
ask() { send "{\"jsonrpc\":\"2.0\",\"id\":$1,\"method\":\"textDocument/completion\",\"params\":{\"textDocument\":{\"uri\":\"$(uri "$2")\"},\"position\":{\"line\":$3,\"character\":$4}}}"; answer "$1"; }
ask 2 modules/hole.gh 2 21; l=$(labels); step "fills asked there use the names the program imported" eval '[[ $l == *"\"label\":\"box 0\""* && $l != *lib.* && $l != *od1_* ]]'
start $lib "${box/$'open b = match b with\n  | Box n -> n'/open b = ?n}"; said $lib; step "a hole inside the module itself is reported there" one "$M" 11 "?n : Nat"
ask 3 $lib 11 9; l=$(labels); step "and filled with the module's own names" eval '[[ -n $l && $l != *od1_* ]]'
start grants/program.gh; said grants/program.gh; step "a program that is lent folders and a program checks clean" clean "$M"
start grants/ungranted.gh; said grants/ungranted.gh; words=$(sed 's/.*"message":"//; s/"[,}].*//; s/\\"/"/g' <<< "$M")
step "one that does not say so is refused as gaucho check refuses it" eval '[[ $(marks "$M") == 1 && -n $words ]] && grep -qF -- "$words" "$examples/grants/ungranted.out"'
send '{"jsonrpc":"2.0","id":9,"method":"shutdown"}'; answer 9; send '{"jsonrpc":"2.0","method":"exit"}'
[[ -z $silent ]] || kill "$server" 2>/dev/null || true; rc=0; wait "$server" || rc=$?; server=; M="exit $rc"; step "exit 0 after shutdown" test "$rc" == 0
exit $bad
