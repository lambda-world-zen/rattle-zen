#!/bin/bash
# Compares what the Gaucho Mach-O reader said with nm, otool and lipo, file by file: compare.sh SAID FOLDER
set -uo pipefail
export LC_ALL=C; said=$1 folder=$2; work=$(mktemp -d "${TMPDIR:-/tmp}/macho-compare.XXXXXX") || exit 2; trap 'rm -rf "$work"' EXIT
cd "$work" || exit 2; mkdir got want; bad=0; seen=0
# What was said of a file, one kind at a time: arch, refused, lib, defined, needed.
got() { awk -v file="$1" -v kind="$2" '{ word = $1; rest = substr($0, length($1) + 2) } word == "file" { on = rest == file; next } on && word == kind { print rest }' "$said" | sort -u; }
while IFS= read -r name; do
  [[ -n $name ]] || continue; path=$folder/$name; seen=$((seen + 1)); refused=$(got "$name" refused | tail -1)
  case $name in short|magic|past)
    if [[ -n $refused ]]; then echo "refused: damaged $name: $refused"; else echo "FAIL not refused: damaged $name"; bad=$((bad + 1)); fi; continue ;; esac
  if ! grep -qxF "file $name" "$said"; then echo "FAIL $name: not read"; bad=$((bad + 1)); continue; fi
  if [[ -n $refused ]]; then echo "FAIL $name: $refused"; bad=$((bad + 1)); continue; fi
  for kind in arch lib defined needed; do got "$name" $kind > got/$kind; done
  lipo -archs "$path" | sed 's/ *$//' > want/arch; : > want/lib
  [[ $name == *.o ]] || otool -L "$path" | awk 'NR > 1 && NF { print $1 }' | sort -u > want/lib
  nm -Uj "$path" 2> /dev/null | sed '/^$/d' | sort -u > want/defined; nm -uj "$path" 2> /dev/null | sed '/^$/d' | sort -u > want/needed
  # Without a name on either side nothing would be compared.
  [[ -s want/arch && -s want/defined ]] || { echo "FAIL $name: Apple's tools say nothing of it"; bad=$((bad + 1)); continue; }
  wrong=0
  for kind in arch lib defined needed; do
    cmp -s got/$kind want/$kind && continue; wrong=1
    echo "FAIL $name $kind: $(comm -23 got/$kind want/$kind | wc -l | tr -d ' ') extra $(comm -23 got/$kind want/$kind | head -3 | tr '\n' ' '), $(comm -13 got/$kind want/$kind | wc -l | tr -d ' ') missing $(comm -13 got/$kind want/$kind | head -3 | tr '\n' ' ')"
  done
  if [[ $wrong == 1 ]]; then bad=$((bad + 1)); else echo "same as Apple's tools: $name, $(cat got/arch), $(wc -l < got/lib | tr -d ' ') libraries, $(wc -l < got/defined | tr -d ' ') defined, $(wc -l < got/needed | tr -d ' ') needed"; fi
done < "$folder/files"
[[ $seen -gt 0 ]] || { echo 'FAIL no files'; bad=1; }
[[ $bad == 0 ]] && echo 'all as expected' || { echo "$bad wrong"; exit 1; }
