#!/bin/bash
# The gaucho command, built and used with no Python and no Rust: bash gaucho/tools/check.sh [STAGE_ONE [RELEASE_DIRECTORY]]
# on a Mac; without STAGE_ONE it is built from the frozen seed. Programs built by the driver must be the ones the shell
# driver builds, routine by routine, though the Gaucho linker lays them out its own way, and print what they should.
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
printf 'main : Unit ->{Grant, Console} Unit\nmain = match withProcess (\\p -> runProgramAt p 0 NoArguments 5000 100) with\n  | Ok _ -> print "lent"\n  | Err e -> print "not lent"\n' > runs.gh
printf 'x' > "$work/in/a"
gives "run" "hello, ñandú [0]" "$g" run hello.gh
gives "run with an import" "42 [0]" "$g" run uses.gh
gives "check" "uses.gh: 2 definitions checked, main among them [0]" "$g" check uses.gh
printf 'import std.fold (Foldable, foldl)\nimport std.list (List(..))\nmain : Unit ->{Console} Unit\nmain = print (showNat (foldl (\\n x -> n + x) 0 (Cons 20 (Cons 22 Nil))))\n' > shares.gh; mkdir -p own/std sub; cp shares.gh sub/deep.gh; printf 'import std.list (mine)\nmain : Unit ->{Console} Unit\nmain = print mine\n' > own/first.gh; printf 'export (mine)\nmine : Text\nmine = "its own"\n' > own/std/list.gh; printf 'import std.none (x)\nmain : Unit ->{Console} Unit\nmain = print x\n' > nostd.gh; printf 'import sub.std.list (List(..))\nmain : Unit ->{Console} Unit\nmain = print "found"\n' > astray.gh
for f in shares sub/deep; do gives "$f imports the shared library" "42 [0]" "$g" run $f.gh; gives "$f is built with it" " [0]" "$g" build $f.gh -o "$work/shares"; gives "$f runs" "42 [0]" env -i "$work/shares"; done
gives "a std of its own comes first" "its own [0]" "$g" run own/first.gh; gives "also in build" " [0]" "$g" build own/first.gh -o "$work/first"; gives "and it runs" "its own [0]" env -i "$work/first"
for v in check build; do for f in nostd:std.none astray:sub.std.list; do got=$("$g" $v ${f%:*}.gh 2>&1) && code=0 || code=$?; expect "$v names the missing module ${f#*:}" "1 no module ${f#*:}" "$code $(grep -o "no module ${f#*:}" <<< "$got" | head -1)"; done; done
gives "build" " [0]" "$g" build uses.gh -o "$work/uses"; gives "the program built" "42 [0]" env -i "$work/uses"
got=$("$g" emit hello.gh | head -c 200); [[ -n $got ]] && echo "ok    emit" || { echo "WRONG emit prints nothing"; bad=1; }
got=$("$g" check wrong.gh 2>&1) && code=0 || code=$?; expect "a mistake is named and ends with 1" "1 --> wrong.gh:2:" "$code $(grep -o -- '--> wrong.gh:2:' <<< "$got" | head -1)"
got=$("$g" run lacks.gh 2>&1) && code=0 || code=$?; expect "a missing import is named" "1 no module lib.none" "$code $(grep -o 'no module lib.none' <<< "$got" | head -1)"
gives "files not lent" "not lent [0]" "$g" run files.gh
gives "files lent" "copied [0]" "$g" run files.gh --files "$work/in" "$work/out"; expect "the file written" xx "$(cat "$work/out/b")"
gives "program flag refused" "gaucho: --program is gone: a Gaucho program starts no other program [64]" "$g" run hello.gh --program /bin/echo
[[ ! -e $work/kit/launch ]] || { echo "WRONG kit contains a launcher"; bad=1; }
# Until the native checker drops the grant, even a program it accepts gets no process.
if grep -q '"withProcess" -> Some' "$root/gaucho/compiler/types/grants.gh"; then
  gives "program grant denied at run time" "not lent [0]" "$g" run runs.gh
else
  for verb in check run build; do
    got=$("$g" "$verb" runs.gh 2>&1) && code=0 || code=$?
    expect "$verb refuses the program grant" "1 starts no other program" "$code $(grep -o 'starts no other program' <<< "$got" | head -1)"
  done
fi
gives "no such file" "gaucho: none.gh is not a .gh file here [66]" "$g" run none.gh
got=$("$g" build hello.gh -o "$work/x.app" 2>&1) && code=0 || code=$?; expect "a name macOS would stop" 64 "$code"
# The reference programs, and lists that must fail for the reason given.
if [[ -d $root/lang/examples ]]; then got=$(cd "$root" && "$g" test gaucho/tools/check/programs 2>&1 | tail -1) || true; expect "the reference programs" "20/20 exact" "$got"; fi
printf '42\n' > uses.out; printf '43\n' > changed.out; mkdir src; printf 'x' > src/a; printf 'copied\na -> xx\n' > w.out; printf 'copied\nb -> xx\n' > b.out; printf 'copied\nb -> xy\n' > bad.out
sed 's/"copied"/"copied\\nb -> xx"/; s/writeFile f "b"/writeFile f "b.out"/' files.gh > w.gh; printf 'f : Nat -> Nat\nf n = if n == 0 then 0 else 1 + f (n + 1)\nmain : Unit ->{Console} Unit\nmain = print (showNat (f 1))\n' > dies.gh
fails() { local code=0 got; echo "$2" > list; got=$("$g" test list 2>&1) || code=$?; expect "test: $1" "$3 0/1 exact [1]" "$(tr '\n' ' ' <<< "$got")[$code]"; }
fails "a changed output" "uses.gh changed.out" "failed uses.gh: another output"
fails "no saved output" "uses.gh none.out" "failed uses.gh: cannot read none.out"
fails "a program that dies" "dies.gh uses.out" "failed dies.gh: the program: it was stopped by signal 11"
fails "another file written" "w.gh bad.out src" "failed w.gh: another output"
fails "a file it did not write" "w.gh w.out src" "failed w.gh: another output"
fails "files not lent" "w.gh b.out" "failed w.gh: another output"
printf 'wrong.gh uses.out\nuses.gh uses.out\nw.gh b.out src\n' > list; code=0; got=$("$g" test list 2>&1) || code=$?
expect "test: one that does not build among good ones" "failed wrong.gh, exact uses.gh exact w.gh 2/3 exact [1]" "$(grep -o 'failed wrong.gh' <<< "$got"), $(grep -v wrong <<< "$got" | grep '^exact\|/3' | tr '\n' ' ')[$code]"
sed 's/b.out" (t ++ t)/b.out" t/' w.gh > lies.gh; fails "a file that is not what it says" "lies.gh b.out src" "failed lies.gh: it wrote something else in b.out"
# The same programs by the shell driver, which Apple's ld joins: the files differ, the routines must not. code prints a
# line for each routine, its name and its instructions; what holds an address, a call, a jump out of the routine or the
# pair that loads an address, is written as the name it leads to, or as outside for what is macOS's.
code() { { nm -n "$1"; echo "= code"; otool -t "$1"; } | awk '
  function hex(s,  n, i) { n = 0; for (i = 1; i <= length(s); i++) n = n * 16 + index("0123456789abcdef", substr(s, i, 1)) - 1; return n }
  function to(a) { return a in at ? at[a] : "outside" }
  function field(w, low, bits) { return int(w / 2 ^ low) % 2 ^ bits }
  function said() { sub(/( 00000000)+$/, "", line); print name, line } # zeros at an end only align what follows
  function signed(n, bits) { return n >= 2 ^ (bits - 1) ? n - 2 ^ bits : n }
  $1 == "=" { on = 1; next }
  !on { if (NF == 3 && $2 ~ /^[Tt]$/ && $3 != "__mh_execute_header") { a = hex($1); if (!(a in at)) at[a] = $3 } next }
  $1 ~ /^[0-9a-f]+$/ && length($1) == 16 { pc = hex($1); for (k = 2; k <= NF; k++) { w[pc] = $k; if (!n) first = pc; n++; pc += 4 } }
  END { for (pc = first; n > 0; n--) {
      if (pc in at) { if (name != "") said(); name = at[pc]; start = pc; line = "" }
      v = hex(w[pc]); top = field(v, 26, 6)
      if (top == 5 || top == 37) { d = pc + 4 * signed(field(v, 0, 26), 26); line = line (top == 5 ? " b:" : " bl:") (d > start && !(d in at) && top == 5 ? d - start : to(d)) }
      else if (field(v, 31, 1) == 1 && field(v, 24, 5) == 16) {
        page = (int(pc / 4096) + signed(field(v, 5, 19) * 4 + field(v, 29, 2), 21)) * 4096; pc += 4; n--; u = hex(w[pc])
        line = line " address" field(v, 0, 5) ":" (field(u, 22, 10) == 580 ? to(page + field(u, 10, 12)) : "outside") }
      else line = line " " w[pc]
      pc += 4 }
    said() }' | sort; }
for c in uses:uses.gh collections:$root/tools/gaucho-std-wired/collections.gh finalisers:$root/tools/gaucho-finalisers/finalisers.rz; do
  n=${c%%:*}; f=${c#*:}; mkdir "$work/s-$n"; cp -R "$work/kit/library" lib "$work/s-$n/"; cp "$f" "$work/s-$n/$n.gh"; [[ -e $n.gh ]] || cp "$f" "$n.gh"; echo "object $n.gh" > "$work/s-$n/job"
  bash "$root/gaucho/compiler/macho/build.sh" "$one" "$work/s-$n" "$work/$n.shell" > "$work/log" 2>&1 || { tail -3 "$work/log"; bad=1; continue; }
  "$g" build "$n.gh" -o "$work/$n.gaucho"; code "$work/$n.shell" > "$work/$n.a"; code "$work/$n.gaucho" > "$work/$n.b"; many=$(wc -l < "$work/$n.b" | tr -d ' ')
  if [[ $many -gt 20 ]] && cmp -s "$work/$n.a" "$work/$n.b"; then echo "ok    $n: its $many routines are those of the shell driver's program"; else echo "WRONG $n: $many routines, $(diff "$work/$n.a" "$work/$n.b" | grep -c '^[<>]') lines differ: $(diff "$work/$n.a" "$work/$n.b" | grep '^[<>]' | head -2 | cut -c1-150)"; bad=1; fi
  printed=${f%.*}; [[ -e $printed.out ]] || { printed=$work/p/uses; printf '42\n' > uses.out; }
  for by in shell gaucho; do # finalisers may clean up two sides in either order: it has a second saved output
    env -i "$work/$n.$by" > "$work/$n.said" 2>&1 || true; if cmp -s "$work/$n.said" "$printed.out" || cmp -s "$work/$n.said" "$printed.alt.out"; then echo "ok    $n by the $by driver prints what is saved"; else echo "WRONG $n by the $by driver: $(head -c 200 "$work/$n.said")"; bad=1; fi; done
  codesign --verify --strict "$work/$n.gaucho" 2> /dev/null && echo "ok    $n is signed as macOS wants it" || { echo "WRONG $n: codesign does not accept it"; bad=1; }
done
# One instruction changed in one routine is seen.
cp "$work/uses.gaucho" "$work/odd"; at=$(otool -l "$work/odd" | awk '$1 == "sectname" {s = $2} s == "__text" && $1 == "offset" {print $2; exit}')
printf '\x1f\x20\x03\xd5' | dd of="$work/odd" bs=1 seek=$((at + 64)) conv=notrunc 2> /dev/null; code "$work/odd" > "$work/odd.b"; expect "a changed instruction is seen" 2 "$(diff "$work/uses.b" "$work/odd.b" | grep -c '^[<>]')"
s=$(perl -MTime::HiRes=time -e 'print time'); "$g" run hello.gh > /dev/null; perl -MTime::HiRes=time -e "printf \"run hello takes %.2f s\n\", time - $s"
expect "nothing left behind" "" "$(ls -d "$work"/gaucho.* 2>/dev/null || true)"
[[ $bad == 0 ]] && echo "all as expected in $SECONDS s"; exit $bad
