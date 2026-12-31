#!/bin/bash
# Gaucho in a real editor: Neovim (pinned release, checked by SHA-256, kept in the job's temporary folder)
# opens demo/chain.gh with gaucho lsp, fills the hole, refuses a stale fill, saves, compiles and runs it.
#   lang/editor/demo/demo.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
tmp=$(mktemp -d "${TMPDIR:-/tmp}/gaucho-editor.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) pkg=nvim-macos-arm64 sum=e7370c530d093f0e3091fb49a0251f541bfa2dcadc09f39acc78521e0f011c47 ;;
  *) echo "no pinned Neovim for $(uname -s)-$(uname -m)"; exit 2 ;;
esac
curl -fsSL "https://github.com/neovim/neovim/releases/download/v0.13.0/$pkg.tar.gz" -o "$tmp/nvim.tgz"
echo "$sum  $tmp/nvim.tgz" | shasum -a 256 -c - >/dev/null
tar -xzf "$tmp/nvim.tgz" -C "$tmp"
xattr -dr com.apple.quarantine "$tmp/$pkg" 2>/dev/null || true
cp "$here/chain.gh" "$tmp/chain.gh"
export GAUCHO="$root/lang/gaucho"
export GAUCHO_HOME=${GAUCHO_HOME:-$tmp/home} XDG_STATE_HOME=$tmp/state XDG_DATA_HOME=$tmp/data
"$GAUCHO" run "$root/lang/examples/hello.gh" >/dev/null  # the native kit is built here, before the editor opens
"$tmp/$pkg/bin/nvim" --headless --clean -u "$here/../nvim/gaucho.lua" "$tmp/chain.gh" -c "luafile $here/demo.lua"
