#!/bin/bash
# lang.sh [KIT/gaucho [RELEASE_DIRECTORY]], on an Apple silicon Mac: the cases under lang/ that only the Rust command tried
# (tools/gaucho-rust-answers/group-a-lang.md), run by the gaucho command of a kit where they stand; nothing under lang/
# is copied into gaucho/ or changed. Without a command one is made from the frozen compiler by gaucho/tools/made.sh.
#   the 13 pattern refusals of lang/compiler/patterns, the 13 module refusals of lang/fork/examples/modules and ok.gh,
#   ungranted.gh of lang/fork/examples/grants, the 20 std programs (19 refusals and their controls) and limits.gh exact,
#   classes.gh and io.gh of lang/fork/examples/mutual and the six-file front end exact in 512 KiB of stack, build.gh
#   run exact, and the path each refusal of lang/examples/modules names from its folder, the checkout and elsewhere.
# A refusal must be a refusal: nothing printed, a failing exit. Its words are those its file says; where our compiler says
# it otherwise the case is listed as "other words" with what it said, and is not counted wrong: the files stay as they
# are. Wrong is a program accepted that must be refused, refused that must run, an output not exact, or a path not named.
# Exit 0 when nothing is wrong.
set -uo pipefail; export LC_ALL=C
here=$(cd "$(dirname "$0")" && pwd -P); root=$(cd "$here/../../.." && pwd -P); lang=$root/lang
[[ $(uname -sm) == 'Darwin arm64' ]] || { echo 'needs an Apple silicon Mac'; exit 2; }
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/refusals-lang.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT
if [[ -n ${1:-} ]]; then gaucho=$(cd "$(dirname "$1")" && pwd -P)/$(basename "$1")
else gaucho=$(bash "$root/gaucho/tools/made.sh" "$work" ${2:+"$2"}) || exit 1; fi
began=$SECONDS; same=0; worded=0; wrong=0
ok() { echo "as its file says  $1"; same=$((same + 1)); }
other() { echo "other words       $1: $2"; worded=$((worded + 1)); }
bad() { echo "WRONG             $1: $2"; wrong=$((wrong + 1)); }
first() { head -1 "$1" | cut -c1-240; }
# refused NAME WORDS: judges the last command, whose exit is in $code and its outputs in $work/out and $work/err.
refused() {
  if [[ $code == 0 || -s $work/out ]]; then bad "$1" "not refused (exit $code): $(first "$work/out")"
  elif grep -Fq -- "$2" "$work/err"; then ok "$1"
  else other "$1" "$(first "$work/err")"; fi
}
# placed NAME FILE:LINE WORDS: the last command refused the program at FILE:LINE, which our compiler writes on a line of its
# own as --> FILE:LINE:COLUMN under the sentence; the saved refusals wrote FILE:LINE:COLUMN WORDS on one line.
placed() {
  if [[ $code == 0 || -s $work/out ]]; then bad "$1" "not refused (exit $code)"
  elif ! grep -Fq -- "--> $2:" "$work/err"; then bad "$1" "not refused at $2: $(first "$work/err") $(grep -m1 -e '-->' "$work/err")"
  elif grep -Fq -- "$3" "$work/err"; then ok "$1"
  else other "$1" "$(first "$work/err")"; fi
}
# exact NAME WANT: the last command ran and printed WANT exactly.
exact() {
  if [[ $code != 0 ]]; then bad "$1" "stopped with $code: $(first "$work/err")"
  elif cmp -s "$2" "$work/out"; then ok "$1"
  else bad "$1" "differs: $(diff "$2" "$work/out" | head -4 | tr '\n' ' ')"; fi
}
does() { "$@" > "$work/out" 2> "$work/err"; code=$?; }

# Patterns: each refused/*.rz says what it must be refused with on its first line. The command takes only the name .gh.
for f in "$lang"/compiler/patterns/refused/*.rz; do
  want=$(sed -n '1s/^-- expect: //p' "$f"); cp "$f" "$work/program.gh"
  does "$gaucho" check "$work/program.gh"; refused "patterns/${f##*/}" "$want"
done

# Modules in several files, each run by its bare name from its folder: ok.gh exact, every other refused at its file and
# line. The saved refusal says FILE:LINE:COLUMN MESSAGE, the command FILE:LINE: MESSAGE.
modules=$lang/fork/examples/modules
for f in "$modules"/*.gh; do
  n=$(basename "$f")
  (cd "$modules" && "$gaucho" run "$n") > "$work/out" 2> "$work/err"; code=$?
  if [[ $n == ok.gh ]]; then exact "modules/ok.gh" "$modules/ok.out"; continue; fi
  want=$(head -1 "${f%.gh}.out" | sed -E 's/^([^ :]+:[0-9]+):[0-9]+ /\1: /'); placed "modules/$n" "${want%%: *}" "${want#*: }"
done

# A use of Files that the function's type does not give.
grants=$lang/fork/examples/grants; mkdir "$work/in" "$work/written"
does "$gaucho" run "$grants/ungranted.gh" --files "$work/in" "$work/written"; refused grants/ungranted.gh "$(cat "$grants/ungranted.out")"

# The library: limits.gh exact; each refused/*.gh checked or refused as its "-- expect:" line says.
std=$lang/fork/examples/std
does "$gaucho" run "$std/limits.gh"; exact std/limits.gh "$std/limits.out"
for f in "$std"/refused/*.gh; do
  n=std/$(basename "$f"); want=$(sed -n '1s/^-- expect: //p' "$f")
  does "$gaucho" check "$f"
  case $want in
    checked) [[ $code == 0 ]] && ok "$n" || bad "$n" "refused: $(first "$work/err")" ;;
    refused:*) refused "$n" "${want#refused: }" ;;
    *) bad "$n" "no expect line" ;;
  esac
done

# Millions of calls between two functions, through a class dictionary and through Io, and the six-file front end with half
# a million numbers in one sum: each built, then run in 512 KiB of stack.
small() { # NAME SOURCE WANT
  if ! "$gaucho" build "$2" -o "$work/small" > "$work/log" 2>&1; then bad "$1" "does not build: $(first "$work/log")"; return; fi
  (ulimit -s 512; "$work/small") > "$work/out" 2> "$work/err"; code=$?; exact "$1 in 512 KiB" "$3"
}
small mutual/classes.gh "$lang/fork/examples/mutual/classes.gh" "$lang/fork/examples/mutual/classes.out"
small mutual/io.gh "$lang/fork/examples/mutual/io.gh" "$lang/fork/examples/mutual/io.out"
app=$lang/examples/modules
small examples/modules/main.gh "$app/main.gh" "$app/main.out"

# The modules of lang/examples/modules found from the program's own folder wherever the command runs, and each refusal
# naming its file from there: by bare name from its folder, by a path from the checkout, by full path from elsewhere. The
# place must be named so; the words after it are judged as above. What the search for a hole's filling found is left out.
elsewhere=$work/elsewhere; mkdir "$elsewhere"
for want in "$app"/refusals/*.out; do
  name=$(basename "${want%.out}").gh
  for way in folder checkout elsewhere; do
    case $way in
      folder) at=$app/refusals; file=$name; prefix= ;;
      checkout) at=$root; file=lang/examples/modules/refusals/$name; prefix=lang/examples/modules/refusals/ ;;
      elsewhere) at=$elsewhere; file=$app/refusals/$name; prefix=$app/refusals/ ;;
    esac
    (cd "$at" && "$gaucho" run "$file") > "$work/out" 2> "$work/said"; code=$?
    grep -v -e '^  fill ' -e '^  (' "$work/said" > "$work/err"
    awk -v p="$prefix" '/^[^ ]+\.gh:[0-9]+:/{print p $0; next} {print}' "$want" | grep -v -e '^  fill ' -e '^  (' > "$work/want"
    line=$(grep -m1 -E '^[^ ]+\.gh:[0-9]+:' "$work/want"); place=$(grep -oE -m1 '^[^ ]+\.gh:[0-9]+' <<< "$line")
    placed "path $name from the $way" "$place" "$(sed -E 's/^[^ ]+\.gh:[0-9]+:([0-9]+:)? //' <<< "$line")"
  done
done
(cd "$elsewhere" && "$gaucho" run "$app/main.gh") > "$work/out" 2> "$work/err"; code=$?; exact "examples/modules/main.gh from elsewhere" "$app/main.out"
(cd "$elsewhere" && "$gaucho" run "$app/build.gh" --files "$app/sources" "$work/written") > "$work/out" 2> "$work/err"; code=$?
exact "examples/modules/build.gh from elsewhere" "$app/build.out"

echo "$same as their files say, $worded in other words, $wrong wrong; $((SECONDS - began)) s with $gaucho"
[[ $wrong == 0 ]]
