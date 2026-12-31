#!/bin/bash
# Writes kit.gh, what gaucho build carries in itself: bash gaucho/tools/native/kit.sh KIT > kit.gh. KIT is a kit of the
# gaucho command (install.sh): its library and the modules of std as texts, its three objects as hexadecimal, 512 bytes to a text.
set -euo pipefail; export LC_ALL=C
kit=$1
written() { # FILE as one Gaucho text
  [[ -z $(tr -dc '\r' < "$1") ]] || { echo "$1 has a carriage return" >&2; return 1; }
  [[ ! -s $1 || -z $(tail -c 1 "$1") ]] || { echo "$1 does not end with a newline" >&2; return 1; }
  printf '"'; sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' -e "s/$(printf '\t')/\\\\t/g" "$1" | awk '{ printf "%s\\n", $0 }'; printf '"'
}
piece() { # NAME FILE: a list of texts, sixteen to a name so that none nests deep
  xxd -p -c 512 "$2" | awk -v name="$1" '
    { if (n % 16 == 0) { if (n) { print ")"; } k = int(n / 16); printf "\n%s%d : List Text -> List Text\n%s%d rest = ", name, k, name, k; open = 0 } else printf " (";
      printf "Cons \"%s\"", $0; n++; if (n % 16 == 0) { printf " rest"; for (i = 1; i < 16; i++) printf ")"; print ""; closed = 1 } else closed = 0 }
    END { if (n % 16) { printf " rest"; for (i = 1; i < n % 16; i++) printf ")"; print "" }
      printf "\n%s : List Text\n%s = ", name, name; last = int((n - 1) / 16); for (k = 0; k <= last; k++) printf "%s%s%d", (k ? " (" : ""), name, k; printf " Nil"; for (k = 0; k < last; k++) printf ")"; print "" }' | grep -vx ')'
}
printf '%s\n' '-- Written by gaucho/tools/native/kit.sh.' 'export (library, shared, standard, grants, scheduling)' 'import syntax.tree (List(..))' 'import syntax.spans (SourceFile(..))' '' 'library : List SourceFile'
printf 'library = '; for n in prelude concurrent host integers text; do printf 'Cons (SourceFile "library/%s.gh" ' "$n"; written "$kit/library/$n.gh"; printf ' True) ('; done; printf 'Nil)))))\n'
printf '\n-- The modules of std, for a program that imports them and has none of its own.\nshared : List SourceFile\nshared = '; ends=; for f in "$kit"/library/std/*.gh; do printf 'Cons (SourceFile "std/%s" ' "${f##*/}"; written "$f"; printf ' False) ('; ends+=')'; done; printf 'Nil%s\n' "$ends"
piece standard "$kit/pieces/std.o"; piece grants "$kit/pieces/host.o"; piece scheduling "$kit/pieces/scheduler.o"
