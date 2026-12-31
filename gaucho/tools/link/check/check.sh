#!/bin/bash
# The link decisions in Gaucho beside the shell driver's, on the Mini, which keeps the seed:
#   bash gaucho/tools/link/check/check.sh [RELEASE_DIRECTORY]
# Stage one builds four programs with the shell driver (gaucho/compiler/macho/build.sh): one that only prints, the
# collections program (library), the grants tour (grants and library) and the finalisers (Io scheduler). The Gaucho
# rule must choose the same objects the shell linked, find no name defined twice and nothing wrong in any linked
# program; a foreign import, a stray definition and the grants' calls without the grants object must each be named.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../../.." && pwd); export LC_ALL=C
release=${1:-/Volumes/TB4/zen-seed/candidate-838259b}; [[ -d $release ]] || { echo "no frozen seed at $release"; exit 76; }
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho-link.XXXXXX")" && pwd -P); trap 'chmod -R u+rwX "$work"; rm -rf "$work"' EXIT
export TMPDIR=$work; cd "$work"; mkdir copy
(cd "$root" && tar cf - gaucho seed tools/gaucho-arm64-whole tools/gaucho-arm64-std tools/gaucho-seed-manifest tools/gaucho-host-wired tools/gaucho-std-wired tools/gaucho-finalisers) | tar xf - -C copy
touch copy/.disposable; bash copy/tools/gaucho-arm64-whole/lay.sh copy
bash copy/seed/build.sh "$release" copy/gaucho/compiler/main.gh "$work/one" > build.log 2>&1 || { grep -v ^note: build.log | tail -20; exit 1; }
echo "stage one built by the seed in $SECONDS s"
lib() { mkdir -p "$1/library"; cp copy/gaucho/std/{prelude,concurrent,host,integers,text}.gh "$1/library/"; }
driver=copy/gaucho/compiler/macho/build.sh
mkdir lent
printf 'main : Unit ->{Console} Unit\nmain = print "hello"\n' > hello.gh
cat copy/tools/gaucho-host-wired/tour.gh copy/tools/gaucho-host-wired/main-pure.gh > tour.gh
for c in hello:hello.gh collections:copy/tools/gaucho-std-wired/collections.gh tour:tour.gh finalisers:copy/tools/gaucho-finalisers/finalisers.rz; do
  name=${c%%:*}; file=${c#*:}; mkdir "$name"; lib "$name"; cp "$file" "$name/main.gh"; echo 'object main.gh' > "$name/job"
  perl -e 'alarm 300; exec @ARGV' bash "$driver" "$work/one" "$name" "lent/$name.bin" > "$name.log" 2>&1 || { echo "FAIL $name does not build"; tail -5 "$name.log"; exit 1; }
  mkdir "$name.out"; env -i "$work/one" "$name" "$name.out" > /dev/null 2>&1 || true; xxd -r -p "$name.out/object.hex" > "lent/$name.o"
  echo "$name" >> lent/cases
done
for p in std host scheduler; do cp "one.objects/$p.o" "lent/$p.o"; done
echo "four programs built by the shell driver"
mkdir src; lib src; cp -R copy/gaucho/compiler/syntax copy/gaucho/store copy/gaucho/tools/macho copy/gaucho/tools/link src/
cp copy/gaucho/tools/link/check/link.gh src/main.gh; echo 'object main.gh' > src/job
perl -e 'alarm 300; exec @ARGV' bash "$driver" "$work/one" src "$work/rule" > rule.log 2>&1 || { echo 'FAIL the rule does not build'; tail -20 rule.log; exit 1; }
mkdir out; perl -e 'alarm 120; exec @ARGV' "$work/rule" lent out > said 2>&1 || true
python3 -I - lent said <<'PY'
import subprocess, sys
lent, said = sys.argv[1], sys.argv[2]
syms = lambda p, flag: set(subprocess.run(["nm", flag, "-j", p], capture_output=True, text=True).stdout.split())
pieces = {p: syms(f"{lent}/{p}.o", "-U") for p in ("std", "host", "scheduler")}
got, cur, faults = {}, None, {}
for line in open(said).read().splitlines():
    w, _, rest = line.partition(" ")
    if w == "case": cur = got.setdefault(rest, {})
    elif w in ("chosen", "twice", "bad") and cur is not None: cur[w] = set(rest.split()) if w == "chosen" else rest
    elif w == "fault": k, _, v = rest.partition(" "); faults[k] = v
bad = 0
for name in open(f"{lent}/cases").read().split():
    linked = syms(f"{lent}/{name}.bin", "-U")
    want = {p for p, d in pieces.items() if d & linked}
    g = got.get(name)
    if g is None: print(f"FAIL {name}: no answer"); bad += 1; continue
    ok = g.get("chosen") == want and g.get("twice") == "" and g.get("bad") == ""
    print(("same as the shell driver: " if ok else "FAIL ") + f"{name} links {' '.join(sorted(want)) or 'nothing more'}" + ("" if ok else f"; Gaucho chose {sorted(g.get('chosen', []))}, twice '{g.get('twice')}', bad '{g.get('bad')}'"))
    bad += not ok
f = faults.get("foreign", "")
ok = "_system" in f and "_evil" in f
print(("named: " if ok else "FAIL not named: ") + f"foreign import and stray definition ({f})"); bad += not ok
f = faults.get("nohost", "")
ok = "unexpected import _openat" in f or "unexpected import _read" in f
print(("named: " if ok else "FAIL not named: ") + f"grants calls without the grants object ({len(f.split('unexpected')) - 1} lines)"); bad += not ok
print("all as expected" if not bad else f"{bad} wrong"); sys.exit(1 if bad else 0)
PY
