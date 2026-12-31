#!/bin/bash
# The native language server end to end, on a Mac: bash check.sh STAGE_ONE LIBRARY
# Builds it with the Gaucho-written compiler (gaucho/editor/build.sh) and drives one scripted editor session.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); work=$(mktemp -d "${TMPDIR:-/tmp}/gaucho-lsp-check.XXXXXX"); trap 'rm -rf "$work"' EXIT
bash "$here/../build.sh" "$1" "$2" "$work/lsp" > "$work/build.log" 2>&1 || tail -c 2000 "$work/build.log"
[[ -x $work/lsp ]] || { echo "the language server does not build"; exit 1; }
python3 -I "$here/session.py" "$work/lsp" "$here/chain.gh"
