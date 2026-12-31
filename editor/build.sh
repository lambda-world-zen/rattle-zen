#!/bin/bash
# Builds the editor's language server: bash gaucho/editor/build.sh STAGE_ONE LIBRARY OUT
# STAGE_ONE is the Gaucho-written compiler, LIBRARY a folder with prelude, concurrent, host, integers and text .gh,
# which are written into the program. Run it as: OUT --input
# The server imports the compiler's own checker and search, so its job folder holds the compiler's modules, the
# editor and the store, with lsp.gh at the root, and the compiler's signed driver builds it.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); gaucho=$(cd "$here/.." && pwd)
one=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); library=$(cd "$2" && pwd); out=$3; [[ $out == /* ]] || out=$PWD/$out
work=$(mktemp -d "${TMPDIR:-/tmp}/gaucho-lsp.XXXXXX"); trap 'rm -rf "$work"' EXIT
mkdir "$work/in"; cd "$gaucho/compiler"
for d in */; do [[ $d == macho/ || $d == arm64/ ]] || cp -R "${d%/}" "$work/in/"; done
cp -R "$gaucho/editor" "$gaucho/store" "$work/in/"; cp "$here/lsp.gh" "$work/in/lsp.gh"
cp -R "$library" "$work/in/library"; echo "object lsp.gh" > "$work/in/job"
# The library the server checks programs with, as text in the program: a server lent only its standard input.
python3 -I - "$library" > "$work/in/editor/library.gh" <<'P'
import sys
d = sys.argv[1]
def lit(t): return '"' + t.replace('\\', '\\\\').replace('"', '\\"').replace('\n', '\\n').replace('\t', '\\t') + '"'
names = ["prelude", "concurrent", "host", "integers", "text"]
print("-- Written by gaucho/editor/build.sh: the library a program is checked with.")
print("export (libraryFiles)\nimport syntax.tree (List(..))\nimport syntax.spans (SourceFile(..))\n")
print("libraryFiles : List SourceFile")
body = "Nil"
for n in reversed(names):
    t = open(f"{d}/{n}.gh", encoding="utf-8").read()
    if "\r" in t: sys.exit(f"{n}.gh has a carriage return")
    body = f'Cons (SourceFile "library/{n}.gh" {lit(t)} True) ({body})'
print("libraryFiles = " + body)
P
bash "$gaucho/compiler/macho/build.sh" "$one" "$work/in" "$out" > "$work/build.log" 2>&1 || { tail -c 2000 "$work/build.log" >&2; exit 1; }
