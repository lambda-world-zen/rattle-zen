#!/bin/bash
# One file with a hole in gaucho lsp, the server built through Rust: bash session.sh FOLDER FILE.gh SERVER LIBRARY...
# Diagnostics, a fill chosen and applied, a fill refused after an edit, a search overtaken by an edit and one cancelled,
# late results dropped, completion, a type mistake, an unknown method, a closed file, shutdown. One line per step, exit 0 only when every step holds.
set -euo pipefail; export LC_ALL=C LANG=C
here=$(cd "$(dirname "$0")" && pwd -P); examples=$(cd "$1" && pwd -P); doc=$2; shift 2
source "$here/../../../../../gaucho/editor/check/editor.sh" "$@"
text=$(cat "$examples/$doc"; echo .); text=${text%.}; before=${text%%\?h*}; line=$(grep -c '' <<< "$before"); line=$((line - 1)); last=${before##*$'\n'}; col=${#last}
at="{\"line\":$line,\"character\":$col}"; td="\"textDocument\":{\"uri\":\"$(uri "$doc")\"}"; fill='bind (map showNat fetch) save'
ask() { echo "{\"jsonrpc\":\"2.0\",\"id\":$1,\"method\":\"$2\",\"params\":$3}"; }
actions() { ask "$1" textDocument/codeAction "{$td,\"range\":{\"start\":$at,\"end\":$at},\"context\":{\"diagnostics\":[]}}"; }
fills() { ask "$1" textDocument/completion "{$td,\"position\":${2:-$at}}"; }
failed() { [[ $1 == *"\"id\":$2,"* ]] && grep -qE "\"error\":\{[^}]*\"code\":$3[,}]" <<< "$1"; }
hole() { one "$1" "$line" "$2" && [[ $1 == *"\"start\":$at"* ]]; }
# The command of the action with this title: the object in the answer that holds it, then its own "command" object.
command_of() { perl -0777 -e 'my $o = qr/(\{(?:[^{}"]++|"(?:\\.|[^"\\])*+"|(?1))*+\})/; my ($m, $t) = @ARGV; $m =~ s/^.*?"result":\[//s; while ($m =~ /$o/g) { my $a = $1; next unless index($a, qq("title":"$t")) >= 0; print $1 if $a =~ /"command":$o/; exit }' "$1" "$2"; }

m=$(ask 1 initialize '{"capabilities":{}}'); m="Content-Length: ${#m}"$'\r\n\r\n'"$m"; for ((i = 0; i < ${#m}; i += 3)); do printf %s "${m:i:3}" >&3 2>/dev/null || { silent=1; break; }; done
answer 1; step "initialize, sent three bytes at a time, offers completion and code actions" eval '[[ $M == *codeActionProvider* && $M == *completionProvider* ]]'
send '{"jsonrpc":"2.0","method":"initialized","params":{}}'; start "$doc"; said "$doc"; step "open: the hole reported at its place" hole "$M" '"message":"1 hole to fill'
send "$(actions 2)"; answer 2; act=$(command_of "$M" "Fill ?h with $fill")
step "a code action at the hole, as a command for version 1" eval '[[ $act == *"\"command\":\"gaucho.fill\""* ]] && grep -qE "\"arguments\":\[\"[^\"]*\",1[],]" <<< "$act" && [[ $M != *"\"edit\":"* ]]'
send "$(ask 20 workspace/executeCommand "${act:-{\}}")"; heard || true; a=$M; heard || true; [[ $a == *workspace/applyEdit* ]] || { t=$a; a=$M; M=$t; }
new=$(sed -n 's/.*"newText":"\([^"]*\)".*/\1/p' <<< "$a"); id=$(grep -oE '"id":("[^"]*"|[0-9]+)' <<< "$a" | head -1 || true); d=$M; M="$a $d"
step "chosen: the server sends the editor an edit for version 1" eval '[[ $new == "$fill" && $a == *"\"version\":1"* && $a == *"\"start\":$at"* && $d == *"\"id\":20,"* && $d == *"\"result\":null"* ]]'
changed "$doc" "${text/\?h/$new}"; send "{\"jsonrpc\":\"2.0\",${id:-\"id\":0},\"result\":{\"applied\":true}}" "$CHANGE"; said "$doc"; step "filled, the program checks clean" clean "$M"
edit "$doc" "$text"; said "$doc"; step "the hole back: reported again" hole "$M" '1 hole to fill'
send "$(ask 21 workspace/executeCommand "${act:-{\}}")"; heard || true; step "the fill offered for version 1, chosen at version 3, is refused and nothing is sent" failed "$M" 21 -32801
changed "$doc" "$text"$'\n-- edited \xc3\xa9\xf0\x9f\x98\x80\n'; send "$(actions 3)" "$CHANGE"; heard || true; a=$M; heard || true; M="$a"$'\n'"$M"
step "a fill asked, then the file edited: answered as changed" eval 'failed "$(grep -F "\"id\":3," <<< "$M")" 3 -32801'
send "$(fills 4)" '{"jsonrpc":"2.0","method":"$/cancelRequest","params":{"id":4}}'; heard || true; step "a fill asked, then cancelled: answered once, as cancelled" failed "$M" 4 -32800
send '{"jsonrpc":"2.0","method":"$/cancelRequest","params":{"id":4}}' "$(ask 8 textDocument/noSuchThing '{}')"; heard || true; step "a second cancel answers nothing; an unknown method is refused" failed "$M" 8 -32601
send "$(fills 4)"; heard || true; step "completion under the same number again lists the fill" eval '[[ $M == *"\"id\":4,"* ]] && labels | grep -qxF "\"label\":\"$fill\""'
edit "$doc" "${text/\?h/fetch}"; said "$doc"; step "a type mistake shown at its place" hole "$M" ''
send "$(fills 6 '{"line":0,"character":3}')"; answer 6; step "no hole under the cursor: nothing offered" eval '[[ $M == *"\"result\":[]"* ]]'
send "{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/didClose\",\"params\":{$td}}" "$(fills 9)"; answer 9; step "a fill asked in a closed file is refused" failed "$M" 9 -32602
send "$(ask 7 shutdown null)"; answer 7; step "shutdown" eval '[[ $M == *"\"result\":null"* ]]'; send '{"jsonrpc":"2.0","method":"exit"}'
[[ -z $silent ]] || kill "$server" 2>/dev/null || true; rc=0; wait "$server" || rc=$?; server=; M="exit $rc"; step "exit 0 after shutdown" test "$rc" == 0
n=$(grep -c 'dropped a late search result' "$work/err" || true); M="$n dropped"; step "the results of the edited and the cancelled request, come late, are dropped" test "$n" == 2
exit $bad
