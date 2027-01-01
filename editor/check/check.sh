#!/bin/bash
# The native language server end to end, on a Mac: bash check.sh STAGE_ONE LIBRARY [LSP]
# Builds it with the Gaucho-written compiler (gaucho/editor/build.sh), or takes LSP already built, and drives one
# scripted editor session over its standard input, with no Python: open chain.gh with a hole, ask completion and code
# actions there, fill it, make a type mistake, put the hole back with letters beyond ASCII beside it, shut down. The
# server takes one message at a time, so a request is never overtaken: an edit or a cancel sent after it changes nothing,
# and a fill names the version it was made for, which the editor compares. Then modules.sh: programs
# of several files (needs lang/fork/examples), and syntax.sh: a project's gaucho.syntax. One line per step, exit 0 only when all hold.
set -euo pipefail; export LC_ALL=C LANG=C
here=$(cd "$(dirname "$0")" && pwd); work=$(mktemp -d "${TMPDIR:-/tmp}/gaucho-lsp-check.XXXXXX"); trap 'rm -rf "$work"' EXIT
if [[ -n ${3:-} ]]; then lsp=$3; else lsp=$work/lsp
  bash "$here/../build.sh" "$1" "$2" "$lsp" > "$work/build.log" 2>&1 || tail -c 2000 "$work/build.log"
fi
[[ -x $lsp ]] || { echo "the language server does not build"; exit 1; }
doc=$here/chain.gh; uri=file:///w/chain.gh
line=$(grep -n '?h' "$doc" | head -1 | cut -d: -f1); line=$((line - 1)); text=$(sed -n "$((line + 1))p" "$doc"); pre=${text%%\?h*}; col=$((${#pre} + 1))
json() { perl -0777 -pe 's/\\/\\\\/g; s/"/\\"/g; s/\n/\\n/g; s/\t/\\t/g' "$1"; }
at="\"line\":$line,\"character\":$col"; fill='bind (map showNat fetch) save'
range() { echo "{\"start\":{\"line\":$line,\"character\":$1},\"end\":{\"line\":$line,\"character\":$2}}"; }
change() { echo "{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/didChange\",\"params\":{\"textDocument\":{\"uri\":\"$uri\",\"version\":$1},\"contentChanges\":[{\"range\":$2,\"text\":\"$3\"}]}}"; }
msgs=(
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}'
  '{"jsonrpc":"2.0","method":"initialized","params":{}}'
  "{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/didOpen\",\"params\":{\"textDocument\":{\"uri\":\"$uri\",\"languageId\":\"gaucho\",\"version\":1,\"text\":\"$(json "$doc")\"}}}"
  "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"textDocument/completion\",\"params\":{\"textDocument\":{\"uri\":\"$uri\"},\"position\":{$at}}}"
  "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"textDocument/codeAction\",\"params\":{\"textDocument\":{\"uri\":\"$uri\"},\"range\":{\"start\":{$at},\"end\":{$at}},\"context\":{\"diagnostics\":[]}}}"
  '{"jsonrpc":"2.0","method":"$/cancelRequest","params":{"id":4}}'
  "{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"textDocument/completion\",\"params\":{\"textDocument\":{\"uri\":\"$uri\"},\"position\":{\"line\":0,\"character\":3}}}"
  "$(change 2 "$(range $((col - 1)) $((col + 1)))" "$fill")"
  "$(change 3 "$(range $((col - 1)) $((col - 1)))" 'save 3 ')"
  "{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/didChange\",\"params\":{\"textDocument\":{\"uri\":\"$uri\",\"version\":4},\"contentChanges\":[{\"text\":\"-- é 😀\\n$(json "$doc")\"}]}}"
  '{"jsonrpc":"2.0","id":3,"method":"shutdown"}'
  '{"jsonrpc":"2.0","method":"exit"}')
for m in "${msgs[@]}"; do printf 'Content-Length: %d\r\n\r\n%s' "$(printf %s "$m" | wc -c)" "$m"; done > "$work/in"
mkdir "$work/none"; rc=0; env -i perl -e 'alarm 600; exec @ARGV' "$lsp" / "$work/none" --input < "$work/in" > "$work/out" || rc=$?
# One message a line, in the order the server wrote them.
perl -0777 -ne 'while (s/^\s*Content-Length: (\d+)\r\n\r\n//) { print substr($_, 0, $1), "\n"; $_ = substr($_, $1) }' "$work/out" > "$work/said"
marks=$(grep -F '"method":"textDocument/publishDiagnostics"' "$work/said" || true); mark() { grep -F "\"version\":$1," <<< "$marks" || true; }
answer() { grep -F "\"id\":$1,\"result\"" "$work/said" || true; }
bad=0; step() { if [[ $2 == 0 ]]; then echo "ok    $1"; else echo "WRONG $1"; bad=1; fi; }
has() { grep -qF -- "$2" <<< "$1" && echo 0 || echo 1; }
step "each request answered once, in order, one cancelled after its answer too" "$([[ $(grep -o '^{"jsonrpc":"2.0","id":[0-9]*' "$work/said" | grep -o '[0-9]*$' | paste -sd' ' -) == '1 2 4 5 3' ]] && echo 0 || echo 1)"
step "only the program is marked" "$([[ -n $marks && $(grep -cvF "\"uri\":\"$uri\"" <<< "$marks") == 0 ]] && echo 0 || echo 1)"
hole="\"diagnostics\":[{\"range\":{\"start\":{\"line\":$line,\"character\":$((col - 1))},\"end\":{\"line\":$line,\"character\":$col}},\"severity\":1,\"source\":\"Gaucho\",\"message\":\"1 hole to fill"
step "the hole reported at its place" "$(has "$(mark 1)" "$hole")"
step "completion offers the chain" "$(has "$(answer 2)" "\"newText\":\"$fill\"")"
action="{\"title\":\"Fill with $fill\",\"kind\":\"quickfix\",\"edit\":{\"documentChanges\":[{\"textDocument\":{\"uri\":\"$uri\",\"version\":1}"
step "a code action for the same fill" "$(has "$(answer 4)" "$action")"
step "filled, the program checks clean" "$(has "$(mark 2)" '"version":2,"diagnostics":[]}')"
step "a type mistake at its place" "$(has "$(mark 3)" '"message":"what is wanted here and what is given do not fit: Text and Nat')"
step "no hole under the cursor, nothing offered" "$([[ $(answer 5) == '{"jsonrpc":"2.0","id":5,"result":[]}' ]] && echo 0 || echo 1)"
back="\"diagnostics\":[{\"range\":{\"start\":{\"line\":$((line + 1)),\"character\":$((col - 1))},"
step "the hole back below a line with é and 😀, reported there" "$(has "$(mark 4)" "$back")"
step "shutdown answered, exit ends it" "$([[ $(answer 3) == '{"jsonrpc":"2.0","id":3,"result":null}' && $rc == 0 ]] && echo 0 || echo 1)"
# Programs of several files, in a session of their own.
examples=$here/../../../lang/fork/examples
if [[ -d $examples ]]; then bash "$here/modules.sh" "$examples" "$lsp" / "$work/none" --input || bad=1; else echo "WRONG no lang/fork/examples beside gaucho: programs of several files not tried"; bad=1; fi
# What a project says of its forms of syntax.
bash "$here/syntax.sh" "$lsp" / "$work/none" --input || bad=1
exit $bad
