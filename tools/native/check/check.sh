#!/bin/bash
# gaucho build as one program: bash gaucho/tools/native/check/check.sh STAGE_ONE [KIT] on a Mac. It must give the bytes
# the command's driver gives, for hello, a program of two files and the compiler itself, also when macOS lets it start
# no program at all; refuse what must be refused; and leave nothing behind.
set -euo pipefail; export LC_ALL=C
here=$(cd "$(dirname "$0")" && pwd -P); tools=$(cd "$here/../.." && pwd -P); gaucho=$(cd "$tools/.." && pwd -P); bad=0
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho-one.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT; export TMPDIR=$work
if [[ -n ${2:-} ]]; then kit=$(cd "$2" && pwd -P); else kit=$work/kit; bash "$tools/install.sh" "$1" "$kit"; fi; echo "kit at $SECONDS s"
cp "$kit/build" "$work/build"; echo "gaucho build is one program of $(stat -f %z "$work/build") bytes, at $SECONDS s"
driven() { # FOLDER PATH OUT: the same program by the command's driver, in a work folder of its own
  rm -rf "$work/d"; mkdir -p "$work/d/in" "$work/d/out"; cp -R "$kit/library" "$work/d/in/library"; cp -R "$kit/pieces" "$work/d/pieces"
  echo "build $2" > "$work/d/request"; "$kit/driver" "$1" "$work/d"; [[ -e $work/d/done ]] && cp "$work/d/program" "$3"; }
whole() { # ARGUMENTS: the gaucho command itself, from its first step to its last, allowed only bash and that program
  sandbox-exec -p "(version 1)(allow default)(deny process-exec (require-not (require-any (literal \"/bin/bash\") (literal \"$kit/gaucho\") (literal \"$kit/build\"))))" "$kit/gaucho" "$@" 2>&1; echo "[$?]"; }
expect() { if [[ $2 == "$3" ]]; then echo "ok    $1"; else echo "WRONG $1: $3 (wanted $2)"; bad=1; fi; }
mkdir -p "$work/p/lib" "$work/out"; cd "$work/p"
mkdir "$work/source"; cp -R "$gaucho/compiler/." "$work/source"; cp -R "$gaucho/std" "$work/source/std" # the compiler, with the library it imports beside it
printf 'main : Unit ->{Console} Unit\nmain = print "hello"\n' > hello.gh; printf 'main : Unit ->{Console} Unit\nmain = print (1 + "a")\n' > wrong.gh
printf 'import lib.twice (twice)\nmain : Unit ->{Console} Unit\nmain = print (showNat (twice 21))\n' > uses.gh; printf 'export (twice)\ntwice : Nat -> Nat\ntwice n = n + n\n' > lib/twice.gh
alone() { # SOURCE_FOLDER PATH NAME: run where macOS refuses every program but this one, and any fork of it
  printf '%s\n%s%s\n' "$(printf %s "$2" | wc -c | tr -d ' ')" "$2" "$3" | sandbox-exec -p "(version 1)(allow default)(deny process-fork)(deny process-exec (require-not (literal \"$work/build\")))" "$work/build" "$1" "$work/out" --input; }
same() { # NAME FOLDER PATH
  expect "$1 is built with no other program" built "$(alone "$2" "$3" "$1")"; driven "$2" "$3" "$work/$1.driver"
  if cmp -s "$work/out/$1" "$work/$1.driver"; then echo "ok    $1: the bytes the driver gives, $(stat -f %z "$work/out/$1")"; else echo "WRONG $1 differs from the driver's"; bad=1; fi
  expect "$1 may be run" 755 "$(stat -f %Lp "$work/out/$1")"; }
same hello "$work/p" hello.gh; expect "hello runs" hello "$(env -i "$work/out/hello")"
same uses "$work/p" uses.gh; expect "uses runs" 42 "$(env -i "$work/out/uses")"
s=$SECONDS; same compiler "$work/source" main.gh; echo "the compiler built twice in $((SECONDS - s)) s"
mkdir "$work/w"; expect "the whole command starts only bash and that program: hello" "[0]" "$(whole build "$work/p/hello.gh" -o "$work/w/hello")"
expect "and the compiler" "[0]" "$(whole build "$work/source/main.gh" -o "$work/w/compiler")"
cmp "$work/w/hello" "$work/out/hello" && cmp "$work/w/compiler" "$work/out/compiler" && echo "ok    both are the same bytes" || bad=1
expect "without -o the program stands here" "[0] hello" "$(cd "$work/w"; rm hello; whole build ../p/hello.gh) $(cd "$work/w"; ls hello)"
expect "a command that needs another program is stopped there" 1 "$(whole check "$work/p/hello.gh" | grep -c 'not permitted' | sed 's/^[1-9].*/1/')"
expect "a mistake ends with 1" "[1]" "$(whole build "$work/p/wrong.gh" -o "$work/w/wrong" | tail -1)"; expect "no such folder" "gaucho: there is no folder $work/none [66]" "$(whole build "$work/p/hello.gh" -o "$work/none/x" | tr '\n' ' ' | sed 's/ $//')"
n=$'end\nof'; echo keep > "$work/w/end"; expect "a name with the end of a line in it" "[0] keep hello" "$(whole build "$work/p/hello.gh" -o "$work/w/$n") $(cat "$work/w/end") $(env -i "$work/w/$n")"
cp hello.gh "$n.gh"; cp hello.gh end; expect "and a source so named" "[0] hello" "$(cd "$work/w"; whole build "$work/p/$n.gh") $(env -i "$work/w/$n")"; rm "$work/w/end" "$work/w/$n" "$n.gh" end
mkdir "$work/w/f" "$work/w/f"$'\n'; expect "a folder so named" "[0]  hello" "$(whole build "$work/p/hello.gh" -o "$work/w/f"$'\n'/hello) $(ls "$work/w/f") $(ls "$work/w/f"$'\n')"; rm -r "$work/w/f" "$work/w/f"$'\n'
expect "not over its own source" "gaucho: hello.gh is the source itself [64]" "$(whole build hello.gh -o hello.gh | tr '\n' ' ' | sed 's/ $//')"
ln -s hello.gh link.gh; expect "a link to a source" "error: link.gh is a link: name the file it leads to [1]" "$(whole build link.gh -o "$work/w/link" | tr '\n' ' ' | sed 's/ $//')"; rm link.gh
expect "nothing else in the folder" "compiler hello" "$(ls -A "$work/w" | tr '\n' ' ' | sed 's/ $//')"
expect "a mistake is named" "--> wrong.gh:2:" "$(alone "$work/p" wrong.gh wrong | grep -o -- '--> wrong.gh:2:' | head -1)"
expect "a missing file" "error: cannot read none.gh" "$(alone "$work/p" none.gh none)"
expect "a name outside the folder" "error: cannot write ../x in the output folder" "$(alone "$work/p" hello.gh ../x)"
expect "no folders" "error: start it with the source folder and the output folder" "$(printf '1\nab\n' | "$work/build" --input)"
expect "no request" "error: that is no request: the length of the source's path, the path, the program's name" "$(printf 'a\nb\n' | "$work/build" "$work/p" "$work/out" --input)"
expect "an old program is replaced whole" built "$(alone "$work/p" uses.gh hello)"; expect "and is the new one" 42 "$(env -i "$work/out/hello")"
expect "nothing left behind" "compiler hello uses" "$(ls -A "$work/out" | tr '\n' ' ' | sed 's/ $//')"
[[ $bad == 0 ]] && echo "all as expected in $SECONDS s"; exit $bad
