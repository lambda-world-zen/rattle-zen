#!/bin/bash
# The linker written in Gaucho (join.gh) against real programs: bash gaucho/tools/link/check/check.sh STAGE_ONE [KIT]
# from anywhere on a Mac. The 20 reference programs and the compiler itself are joined by it with no help from Apple's
# ld, signed with codesign, and must print what is saved; the compiler it joined must compile its own source to the
# same bytes as the one Apple's ld joined. The same objects must give the same file, and damaged ones are refused.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd -P); gaucho=$(cd "$here/../../.." && pwd -P); root=$(cd "$gaucho/.." && pwd -P); export LC_ALL=C
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho-join.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT; export TMPDIR=$work; bad=0
kit=${2:-$work/kit}; [[ -n ${2:-} ]] || bash "$gaucho/tools/install.sh" "$1" "$kit"
mkdir -p "$work/src/store"; cp -R "$gaucho/compiler/syntax" "$gaucho/std" "$gaucho/tools/macho" "$gaucho/tools/link" "$work/src/"; cp "$gaucho/store/buffer.gh" "$work/src/store/"; cp "$here/try.gh" "$work/src/"
"$kit/gaucho" build "$work/src/try.gh" -o "$work/try"; echo "linker built at $SECONDS s"
object() { # FOLDER SOURCE_FOLDER FILE: the compiler's object of a program, in FOLDER/o beside the pieces
  mkdir -p "$1/o" "$1/hex" "$1/out"; cp -R "$2/." "$1/in"; rm -rf "$1/in/library"; cp -R "$kit/library" "$1/in/library"; [[ ! -e $1/in/syntax || -e $1/in/std ]] || cp -R "$gaucho/std" "$1/in/std"; echo "object $3" > "$1/in/job"
  env -i "$kit/compiler" "$1/in" "$1/hex" > "$1/said" 2>&1 || true; xxd -r -p "$1/hex/object.hex" > "$1/o/program.o"; cp "$kit"/pieces/*.o "$1/o/"; }
joined() { [[ $(env -i "$work/try" "$1/o" "$1/out") == joined ]] && cp "$1/out/unsigned" "$1/program" && chmod +x "$1/program" && codesign --sign - --timestamp=none "$1/program" 2> /dev/null && codesign --verify --strict "$1/program"; }
reference() { # NUMBER PROGRAM SAVED [LENT]
  local d=$work/r$1 args=(); mkdir "$d"; object "$d" "$root/$(dirname "$2")" "$(basename "$2")"
  if [[ -n ${4:-} ]]; then mkdir "$d/w"; args=("$root/$4" "$d/w"); fi
  if joined "$d" && (cd "$d" && env -i ./program ${args[@]+"${args[@]}"}) > "$d/got" 2>&1 && cmp -s "$d/got" "$root/$3"; then echo "exact $2"; else echo "WRONG $2: $(head -c 200 "$d/got" 2>/dev/null)"; fi; }
n=0; while read -r program saved lent; do n=$((n + 1)); reference "$n" "$program" "$saved" "$lent" > "$work/said.$n" & [[ $((n % 5)) != 0 ]] || wait; done < "$gaucho/tools/check/programs"; wait
cat "$work"/said.*; good=$(cat "$work"/said.* | grep -c '^exact ' || true); echo "$good/$n exact at $SECONDS s"; [[ $good == "$n" && $n == 20 ]] || bad=1
# The compiler itself.
c=$work/compiler; mkdir "$c"; object "$c" "$gaucho/compiler" main.gh; s=$SECONDS
if joined "$c" && mkdir "$c/again" && env -i "$c/program" "$c/in" "$c/again" > "$c/said" 2>&1 && cmp "$c/hex/object.hex" "$c/again/object.hex"; then echo "ok    the compiler it joined, $(stat -f %z "$c/program") bytes, makes its own object again, at $SECONDS s"; else echo "WRONG the compiler it joined"; bad=1; fi
mkdir "$c/twin"; env -i "$work/try" "$c/o" "$c/twin" > /dev/null; if cmp -s "$c/out/unsigned" "$c/twin/unsigned"; then echo "ok    the same objects give the same file"; else echo "WRONG two joins differ"; bad=1; fi
if ! command -v dyld_info > /dev/null; then echo "not checked: no dyld_info here"; elif said=$(dyld_info -validate_only "$c/program" 2>&1) && ! grep -qiE 'missing|invalid|error|malformed' <<< "$said"; then echo "ok    Apple's dyld_info finds nothing wrong"; else echo "WRONG dyld_info: $said"; bad=1; fi
refused() { # WHY WORDS: what FOLDER $work/x says
  local got; mkdir -p "$work/x.out"; got=$(env -i "$work/try" "$work/x" "$work/x.out" 2>&1) || true; if [[ $got == "refused: "*"$2"* && ! -e $work/x.out/unsigned ]]; then echo "ok    refused, $1: ${got#refused: }"; else echo "WRONG $1: $got"; bad=1; fi; rm -rf "$work/x"; }
fresh() { mkdir "$work/x"; cp "$work/r1/o/program.o" "$work/x/"; }
fresh; touch "$work/x/twice"; refused "a program given twice" "defined twice: _"
mkdir "$work/x"; cp "$kit/pieces/std.o" "$work/x/program.o"; refused "no program among them" "no _main"
fresh; head -c 900 "$work/x/program.o" > "$work/x/p"; mv "$work/x/p" "$work/x/program.o"; refused "an object cut short" "past the file"
mkdir "$work/x"; echo 'int seen = 3; int main(void) { return seen; }' | cc -c -x c - -o "$work/x/program.o"; refused "an object with variables, from C" "section"
fresh; at=$(otool -l "$work/x/program.o" | awk '$1=="reloff"{print $2; exit}'); printf '\x1d' | dd of="$work/x/program.o" bs=1 seek=$((at + 7)) conv=notrunc 2> /dev/null; refused "a kind of place it does not know" "a kind of place it does not know"
mkdir "$work/x"; echo 'main: ret' | sed 's/^main/.globl _main\n_main/' | cc -arch x86_64 -c -x assembler - -o "$work/x/program.o"; refused "an object for Intel" "not for ARM64"
[[ $bad == 0 ]] && echo "all as expected in $SECONDS s" || echo 'not as expected'; exit $bad
