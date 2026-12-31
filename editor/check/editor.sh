# A scripted editor for a language server, with no Python, for the checks here and for lang/fork/gaucho/src/lsp:
#   examples=FOLDER; source editor.sh SERVER [ARGUMENTS]
# It starts the server over two pipes and waits for each answer before it goes on. Files are named from FOLDER.
work=$(mktemp -d "${TMPDIR:-/tmp}/gaucho-lsp-session.XXXXXX"); server=; trap '[[ -z $server ]] || kill "$server" 2>/dev/null || true; rm -rf "$work"' EXIT
mkfifo "$work/to" "$work/from"
env -i perl -e 'alarm 600; exec @ARGV' "$@" < "$work/to" > "$work/from" 2> "$work/err" & server=$!
exec 3> "$work/to" 4< "$work/from"
trap '' PIPE; silent=
send() { # MESSAGE..., several at once in one write
  local f=() m; for m in "$@"; do f+=("${#m}" "$m"); done
  [[ -n $silent ]] || printf 'Content-Length: %d\r\n\r\n%s' "${f[@]}" >&3 2>/dev/null || silent=1
}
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
edit() { changed "$@"; send "$CHANGE"; } # NAME TEXT, the whole text again
changed() { # the same, left in CHANGE
  local k; k=$(key "$1"); eval "$k=\$(($k + 1))"
  CHANGE="{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/didChange\",\"params\":{\"textDocument\":{\"uri\":\"$(uri "$1")\",\"version\":${!k}},\"contentChanges\":[{\"text\":\"$(printf '%s' "$2" | json)\"}]}}"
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
