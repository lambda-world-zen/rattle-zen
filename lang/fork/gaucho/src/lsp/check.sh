#!/bin/bash
# gaucho lsp, built with rustc from the compiler's own modules, driven by a scripted editor over a real
# pipe on cases/chain.gh: diagnostics, a hole-fill code action applied, completion, a fill refused after an
# edit, a cancel, a late result dropped (session.sh); then programs of several files (modules.sh of gaucho/editor/check). Then, when nvim is installed, the same in a real editor (editor.sh).
#   lsp/check.sh
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
root=$(cd ../../../../.. && pwd)
src=..
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/crate/identity" "$work/crate/store/index" "$work/crate/search" "$work/crate/lsp"
cp "$src/syntax.rs" "$src/capture.rs" "$src/matrix.rs" "$src/bindings.rs" "$src/linked.rs" "$src/resolve.rs" "$src/check.rs" "$work/crate/"
cp "$src"/identity/{mod,encode,sha256,store}.rs "$work/crate/identity/"
cp "$src"/store/{mod,data,git,lock,invalidate,index}.rs "$work/crate/store/"
cp "$src/store/index/search.rs" "$work/crate/store/index/"
cp "$src/search/mod.rs" "$work/crate/search/"
cp mod.rs edit.rs diagnostic.rs requests.rs wire.rs "$work/crate/lsp/"
cp main.rs "$work/crate/main.rs"
rustc --edition 2021 -O -D warnings "$work/crate/main.rs" -o "$work/gaucho-lsp"
lib=$root/lang/std/typeclass/prelude.rz
bash session.sh ../search/cases chain.gh "$work/gaucho-lsp" "$lib"
std=$root/lang/std
bash "$root/gaucho/editor/check/modules.sh" "$root/lang/fork/examples" "$work/gaucho-lsp" "$lib" "$std/typeclass/concurrent.rz" "$std/host/host.gh" "$std/integers/integers.gh" "$std/text/text.gh"
if [[ $(uname -s)-$(uname -m) == Darwin-arm64 ]]; then bash "$root/lang/editor/demo/demo.sh" "$work/gaucho-lsp"; fi
