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
# Each file becomes one Gaucho text: backslash, quote, newline and tab written as the language writes them.
written() { # FILE
  [[ -z $(LC_ALL=C tr -dc '\r' < "$1") ]] || { echo "$(basename "$1") has a carriage return" >&2; return 1; }
  [[ ! -s $1 || -z $(tail -c 1 "$1") ]] || { echo "$(basename "$1") does not end with a newline" >&2; return 1; }
  printf '"'; LC_ALL=C sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' -e "s/$(printf '\t')/\\\\t/g" "$1" | LC_ALL=C awk '{ printf "%s\\n", $0 }'; printf '"'
}
{ printf '%s\n' '-- Written by gaucho/editor/build.sh: the library a program is checked with.' 'export (libraryFiles, shelf)' 'import syntax.tree (List(..))' 'import syntax.spans (SourceFile(..))' '' 'libraryFiles : List SourceFile'
  printf 'libraryFiles = '
  for n in prelude concurrent host integers text; do printf 'Cons (SourceFile "library/%s.gh" ' "$n"; written "$library/$n.gh"; printf ' True) ('; done
  printf 'Nil)))))\n\n-- What a program imports as std.NAME.\nshelf : List SourceFile\nshelf = '; ends=
  for f in "$gaucho"/std/*.gh; do grep -q '^export ' "$f" || continue; printf 'Cons (SourceFile "std/%s" ' "$(basename "$f")"; written "$f"; printf ' False) ('; ends+=')'; done
  printf 'Nil%s\n' "$ends"; } > "$work/in/editor/library.gh"
bash "$gaucho/compiler/macho/build.sh" "$one" "$work/in" "$out" > "$work/build.log" 2>&1 || { tail -c 2000 "$work/build.log" >&2; exit 1; }
