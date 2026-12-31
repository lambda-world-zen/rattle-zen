#!/bin/bash
# Gaucho in Neovim with no Rust: on the Mini, which keeps the frozen seed: bash demo.sh [RELEASE_DIRECTORY]
# The seed builds stage one of the Gaucho-written compiler; stage one builds the language server (gaucho/editor/build.sh);
# a pinned Neovim (checked by SHA-256, kept in the job's temporary folder) opens chain.gh with that server, sees the
# hole, refuses a fill offered before an edit, applies the fresh fill and saves; stage one then builds the saved file
# through the signed driver and it must print saved. Nothing in gaucho/ is changed: everything runs in a copy.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../.." && pwd); export LC_ALL=C
release=${1:-/Volumes/TB4/zen-seed/candidate-838259b}; [[ -d $release ]] || { echo "no frozen seed at $release"; exit 76; }
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho-nvim.XXXXXX")" && pwd -P); trap 'chmod -R u+rwX "$work"; rm -rf "$work"' EXIT
export TMPDIR=$work; std=$release/release/lang/std; mkdir "$work/copy" "$work/library"; cd "$work"
(cd "$root" && tar cf - gaucho lang seed tools) | tar xf - -C copy; touch copy/.disposable; bash copy/tools/gaucho-arm64-whole/lay.sh copy
cp "$std/typeclass/prelude.rz" library/prelude.gh; cp "$std/typeclass/concurrent.rz" library/concurrent.gh
cp "$std/host/host.gh" "$std/integers/integers.gh" "$std/text/text.gh" library/
bash copy/seed/build.sh "$release" copy/gaucho/compiler/main.gh "$work/one" > build.log 2>&1 || { grep -v ^note: build.log | tail -20; exit 1; }
bash copy/gaucho/editor/build.sh "$work/one" "$work/library" "$work/lsp" > lsp.log 2>&1 || { tail -20 lsp.log; exit 1; }
echo "stage one and the language server built in $SECONDS s, no Rust"
pkg=nvim-macos-arm64; sum=e7370c530d093f0e3091fb49a0251f541bfa2dcadc09f39acc78521e0f011c47
curl -fsSL "https://github.com/neovim/neovim/releases/download/v0.13.0/$pkg.tar.gz" -o nvim.tgz
echo "$sum  nvim.tgz" | shasum -a 256 -c - >/dev/null; tar -xzf nvim.tgz; xattr -dr com.apple.quarantine $pkg 2>/dev/null || true
mkdir edit; cp "$here/chain.gh" edit/chain.gh
GAUCHO_LSP=$work/lsp XDG_STATE_HOME=$work/state XDG_DATA_HOME=$work/data XDG_CONFIG_HOME=$work/config \
  perl -e 'alarm 600; exec @ARGV' "$pkg/bin/nvim" --headless --clean -u "$here/gaucho.lua" edit/chain.gh -c "luafile $here/demo.lua"
grep -qx 'step = bind (map showNat fetch) save' edit/chain.gh || { echo "WRONG the saved file does not hold the fill"; exit 1; }
mkdir prog; cp edit/chain.gh prog/chain.gh; cp -R library prog/library; echo "object chain.gh" > prog/job
perl -e 'alarm 300; exec @ARGV' bash copy/gaucho/compiler/macho/build.sh "$work/one" prog "$work/chain" > run.log 2>&1 || { tail -20 run.log; exit 1; }
said=$(env -i ./chain); echo "  the saved file, built and run: $said"
[[ $said == saved ]] || { echo "WRONG it should print saved"; exit 1; }
echo 'all as expected'
