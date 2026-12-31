#!/bin/bash
# Programs signed by Gaucho code beside Apple's codesign, on a Mac: bash gaucho/sign/check/check.sh [STAGE_ONE]
# Without STAGE_ONE, the compiler written in Gaucho, the frozen seed builds it (on the Mini). Three programs, hello, the
# signer itself and the compiler, lose their signature and get one from sign.gh: it must be the bytes codesign gives
# (on macOS 27 codesign hashes pages of 16384 bytes, equally valid, so there the bytes are not compared),
# codesign must accept it and the program must start. A byte changed after signing must be noticed, and what cannot be
# signed refused for its own reason. codesign is used here only to judge.
set -euo pipefail; export LC_ALL=C LANG=C
here=$(cd "$(dirname "$0")" && pwd -P); gaucho=$(cd "$here/../.." && pwd -P); root=$(cd "$gaucho/.." && pwd -P)
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho-sign.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT; export TMPDIR=$work
release=/Volumes/TB4/zen-seed/candidate-838259b; one=${1:-$work/one}
[[ -n ${1:-} ]] || bash "$root/seed/build.sh" "$release" "$gaucho/compiler/main.gh" "$one" > "$work/log" 2>&1 || { tail -5 "$work/log"; exit 1; }
one=$(cd "$(dirname "$one")" && pwd -P)/$(basename "$one"); cd "$work"; mkdir hello src lent out apple
built() { mkdir -p "$1/library"; cp "$gaucho"/std/{prelude,concurrent,host,integers,text}.gh "$1/library/"; echo 'object main.gh' > "$1/job"
  bash "$gaucho/compiler/macho/build.sh" "$one" "$1" "$2" > log 2>&1 || { echo "FAIL $1 does not build"; tail -c 3000 log; exit 1; }; }
printf 'main : Unit ->{Console} Unit\nmain = print "hello"\n' > hello/main.gh
cp -R "$gaucho/compiler/syntax" "$gaucho/store" "$gaucho/std" src/; mkdir src/sign; cp "$gaucho/sign/sign.gh" src/sign/; cp "$here/sign.gh" src/main.gh
built hello "$work/apple/hello"; built src "$work/signer"; cp signer apple/signer; cp "$one" apple/compiler; echo "built at $SECONDS s"
for n in hello signer compiler; do codesign --remove-signature apple/$n; cp apple/$n lent/$n; codesign --sign - --timestamp=none apple/$n 2>/dev/null; done
changed() { cp "$1" "$2"; printf "$4" | dd of="$2" bs=1 seek="$3" conv=notrunc 2>/dev/null; }
cp apple/hello lent/already; changed lent/hello lent/intel 4 '\007'; changed lent/hello lent/object 12 '\001'; echo 'not a program at all, only text' > lent/text
head -c 200 lent/hello > lent/cut; { cat lent/hello; echo more; } > lent/longer; : > lent/empty
at=$(perl -0777 -ne 'print index($_, "__text\0") + 48' lent/hello); end=$((32 + $(od -An -tu4 -j20 -N4 lent/hello)))
changed lent/hello lent/full "$at" "$(printf '\\%03o\\%03o\\000\\000' $(((end + 8) % 256)) $(((end + 8) / 256)))" # the first section 8 bytes after the commands
changed lent/hello lent/busy $((end + 15)) '\001'
printf '%s\n' hello signer compiler already intel object text cut longer empty full busy > lent/cases
s=$SECONDS; perl -e 'alarm 200; exec @ARGV' ./signer lent out > said 2>&1 || true; echo "signed in $((SECONDS - s)) s"
bad=0; expect() { if [[ $2 == "$3" ]]; then echo "ok    $1"; else echo "WRONG $1: $3 (wanted $2)"; bad=1; fi; }
for n in hello signer compiler; do
  expect "$n: signed" "$n: signed" "$(grep "^$n:" said || head -3 said)"; [[ -e out/$n.signed ]] || continue
  hashed=$(codesign -dvv apple/$n 2>&1 | sed -n 's/.* hashes=\([0-9]*\)+2 .*/\1/p'); size=$(stat -f %z lent/$n)
  if [[ $hashed == $(((size + 16383) / 16384)) ]]; then echo "      $n: this Mac's codesign hashes larger pages, bytes not compared"
  else expect "$n: the bytes codesign gives" same "$(cmp out/$n.signed apple/$n 2>&1 && echo same)"; fi
  chmod 755 out/$n.signed; expect "$n: codesign accepts it" yes "$(codesign --verify --strict out/$n.signed 2>&1 && echo yes)"
done
expect "hello starts" hello "$(env -i out/hello.signed 2>&1)"
[[ ! -e out/signer.signed ]] || { mkdir again; perl -e 'alarm 200; exec @ARGV' out/signer.signed lent again > /dev/null 2>&1 || true; expect "the signer it signed signs the same" same "$(cmp again/compiler.signed out/compiler.signed 2>&1 && echo same)"; }
if [[ -e out/compiler.signed ]]; then mkdir made; env -i out/compiler.signed hello made > /dev/null 2>&1 || true; mkdir made2; env -i "$one" hello made2 > /dev/null 2>&1 || true; expect "the compiler it signed compiles the same" same "$(cmp made/object.hex made2/object.hex 2>&1 && echo same)"; fi
if [[ -e out/hello.signed ]]; then changed out/hello.signed touched 16500 'zz'; chmod 755 touched
  expect "a byte changed after signing is noticed" noticed "$(codesign --verify --strict touched 2>/dev/null || echo noticed)"; code=0; (env -i ./touched) > /dev/null 2>&1 || code=$?; echo "      started all the same it ends with $code"; fi
no() { expect "refused: $2" "$1: $2" "$(grep "^$1:" said || true)"; }
no already "it is signed already"; no intel "not for arm64"; no object "a Mach-O file that is not a program"; no text "not a Mach-O program"; no empty "not a Mach-O program"
no cut "its load commands are cut short"; no longer "something follows its last segment"; no full "no room in its header for a signature"
no busy "something is written where the signature's command goes"; no unnamed "a program needs a name to be signed"
[[ $bad == 0 ]] && echo "all as expected in $SECONDS s"; exit $bad
