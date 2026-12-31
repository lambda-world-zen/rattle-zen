#!/bin/bash
# The gaucho command, built and used with no Python and no Rust: bash gaucho/tools/check.sh [STAGE_ONE [RELEASE_DIRECTORY]]
# on a Mac; without STAGE_ONE it is built from the frozen seed. Programs built by the driver must be the ones the shell
# driver builds, but for ld's number and the signature over it, and must print what they should.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd -P); root=$(cd "$here/../.." && pwd -P); export LC_ALL=C
release=${2:-/Volumes/TB4/zen-seed/candidate-838259b}
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho-command.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT; export TMPDIR=$work
one=${1:-$work/one}; [[ -n ${1:-} ]] || bash "$root/seed/build.sh" "$release" "$root/gaucho/compiler/main.gh" "$one" > "$work/log" 2>&1 || { tail -5 "$work/log"; exit 1; }
bash "$here/install.sh" "$one" "$work/kit"; echo "kit made, $(du -sh "$work/kit" | cut -f1 | tr -d ' '), at $SECONDS s"
g=$work/kit/gaucho; bad=0; mkdir "$work/p" "$work/p/lib" "$work/in" "$work/out"; cd "$work/p"
expect() { if [[ $2 == "$3" ]]; then echo "ok    $1"; else echo "WRONG $1: $3 (wanted $2)"; bad=1; fi; }
gives() { local name=$1 want=$2 code=0 got; shift 2; got=$("$@" 2>&1) || code=$?; expect "$name" "$want" "$got [$code]"; }
printf 'main : Unit ->{Console} Unit\nmain = print "hello, \xc3\xb1and\xc3\xba"\n' > hello.gh
printf 'import lib.twice (twice)\nmain : Unit ->{Console} Unit\nmain = print (showNat (twice 21))\n' > uses.gh
printf 'export (twice)\ntwice : Nat -> Nat\ntwice n = n + n\n' > lib/twice.gh
printf 'main : Unit ->{Console} Unit\nmain = print (1 + "a")\n' > wrong.gh; printf 'import lib.none (x)\nmain : Unit ->{Console} Unit\nmain = print x\n' > lacks.gh
printf 'main : Unit ->{Grant, Console} Unit\nmain = match withFiles (\\f -> match readFile f Source "a" 100 with\n  | Ok t -> writeFile f "b" (t ++ t)\n  | Err e -> Err e) with\n  | Ok (Ok u) -> print "copied"\n  | _ -> print "not lent"\n' > files.gh
printf 'say : Result HostError Finished -> Text\nsay r = match r with\n  | Ok (Finished n o e) -> showNat n ++ " " ++ o\n  | Err e -> "refused\\n"\n\nmain : Unit ->{Grant, Console} Unit\nmain = match withProcess (\\p -> say (runProgramAt p 0 (Argument "a b" NoArguments) 5000 100) ++ say (runProgramAt p 1 NoArguments 5000 100) ++ say (runProgramAt p 2 NoArguments 5000 100)) with\n  | Ok t -> print t\n  | Err e -> print "not lent"\n' > runs.gh
printf 'x' > "$work/in/a"
gives "run" "hello, ñandú [0]" "$g" run hello.gh
gives "run with an import" "42 [0]" "$g" run uses.gh
gives "check" "uses.gh: 2 definitions checked, main among them [0]" "$g" check uses.gh
gives "build" " [0]" "$g" build uses.gh -o "$work/uses"; gives "the program built" "42 [0]" env -i "$work/uses"
got=$("$g" emit hello.gh | head -c 200); [[ -n $got ]] && echo "ok    emit" || { echo "WRONG emit prints nothing"; bad=1; }
got=$("$g" check wrong.gh 2>&1) && code=0 || code=$?; expect "a mistake is named and ends with 1" "1 --> wrong.gh:2:" "$code $(grep -o -- '--> wrong.gh:2:' <<< "$got" | head -1)"
got=$("$g" run lacks.gh 2>&1) && code=0 || code=$?; expect "a missing import is named" "1 no module lib.none" "$code $(grep -o 'no module lib.none' <<< "$got" | head -1)"
gives "files not lent" "not lent [0]" "$g" run files.gh
gives "files lent" "copied [0]" "$g" run files.gh --files "$work/in" "$work/out"; expect "the file written" xx "$(cat "$work/out/b")"
gives "programs not lent" "not lent [0]" "$g" run runs.gh
gives "two programs lent" $'0 a b\n1 refused [0]' "$g" run runs.gh --program /bin/echo --program /usr/bin/false
gives "no such file" "gaucho: none.gh is not a .gh file here [66]" "$g" run none.gh
got=$("$g" build hello.gh -o "$work/x.app" 2>&1) && code=0 || code=$?; expect "a name macOS would stop" 64 "$code"
# The same programs by the shell driver.
bare() { cp "$1" "$work/bare"; codesign --remove-signature "$work/bare"; at=$(otool -l "$work/bare" | awk '/uuid/ {print $2}' | tr -d -); xxd -p "$work/bare" | tr -d '\n' | sed "s/$(tr A-F a-f <<< "$at")//" | shasum -a 256 | cut -c1-16; }
for c in uses:uses.gh collections:$root/tools/gaucho-std-wired/collections.gh finalisers:$root/tools/gaucho-finalisers/finalisers.rz; do
  n=${c%%:*}; f=${c#*:}; mkdir "$work/s-$n"; cp -R "$work/kit/library" lib "$work/s-$n/"; cp "$f" "$work/s-$n/$n.gh"; [[ -e $n.gh ]] || cp "$f" "$n.gh"; echo "object $n.gh" > "$work/s-$n/job"
  bash "$root/gaucho/compiler/macho/build.sh" "$one" "$work/s-$n" "$work/$n.shell" > "$work/log" 2>&1 || { tail -3 "$work/log"; bad=1; continue; }
  "$g" build "$n.gh" -o "$work/$n.gaucho"; expect "$n, the shell driver's program" "$(bare "$work/$n.shell")" "$(bare "$work/$n.gaucho")"
done
s=$(perl -MTime::HiRes=time -e 'print time'); "$g" run hello.gh > /dev/null; perl -MTime::HiRes=time -e "printf \"run hello takes %.2f s\n\", time - $s"
expect "nothing left behind" "" "$(ls -d "$work"/gaucho.* 2>/dev/null || true)"
[[ $bad == 0 ]] && echo "all as expected in $SECONDS s"; exit $bad
