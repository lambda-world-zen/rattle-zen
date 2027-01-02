#!/bin/bash
# Makes the gaucho command's kit: bash gaucho/tools/install.sh STAGE_ONE KIT. STAGE_ONE is the compiler written in Gaucho,
# already built; KIT must not exist. The driver is first built by the shell driver, then builds the runtime's three
# objects and itself twice, which must come out the same bytes. Then KIT/gaucho needs nothing of this checkout.
set -euo pipefail
export LC_ALL=C
[[ $# == 2 && $(uname -sm) == 'Darwin arm64' ]] || { echo 'usage on Apple silicon: install.sh STAGE_ONE NEW_KIT_FOLDER' >&2; exit 64; }
tools=$(cd "$(dirname "$0")" && pwd -P); gaucho=$(cd "$tools/.." && pwd -P); [[ ! -e $2 ]] || { echo "$2 already exists" >&2; exit 1; }
one=$(cd "$(dirname "$1")" && pwd -P)/$(basename "$1"); mkdir -p "$2"; kit=$(cd "$2" && pwd -P)
work=$(mktemp -d "$kit/.work.XXXXXX"); work=$(cd "$work" && pwd -P); ready=0; trap 'rm -rf "$work"; [[ $ready == 1 ]] || rm -rf "${kit:?}"' EXIT
mkdir "$kit/library" "$kit/pieces"; cp "$one" "$kit/compiler"; cp "$gaucho"/std/{prelude,concurrent,host,integers,text}.gh "$kit/library/"
mkdir "$kit/library/std"; for f in "$gaucho"/std/*.gh; do ! grep -q '^export ' "$f" || cp "$f" "$kit/library/std/"; done # what a program imports as std.NAME
cp -R "$gaucho/learn" "$kit/learn" # what gaucho explain prints
mkdir "$work/src"; cp -R "$gaucho/compiler"/{syntax,core,types,arm64,macho} "$gaucho/store" "$gaucho/sign" "$gaucho/std" "$tools/macho" "$tools/link" "$work/src/"; cp "$tools"/{driver,carried,testcache}.gh "$work/src/"
cp -R "$kit/library" "$work/src/library"; echo 'object driver.gh' > "$work/src/job"
bash "$gaucho/compiler/macho/build.sh" "$kit/compiler" "$work/src" "$work/driver" > "$work/log" 2>&1 || { tail -c 3000 "$work/log" >&2; exit 1; }
rm -rf "$kit/compiler.objects"
drive() { # VERB FOLDER FILE: runs the driver in a work folder of its own, $work/at
  rm -rf "$work/at"; mkdir "$work/at" "$work/at/in" "$work/at/out" "$work/at/pieces"; cp -R "$kit/library" "$work/at/in/library"
  cp "$kit"/pieces/*.o "$work/at/pieces/" 2>/dev/null || true; echo "$1 $3" > "$work/at/request"
  "$work/driver" "$2" "$work/at" > "$work/said"
  [[ -e $work/at/done ]] || { echo "install: $1 $3 failed" >&2; cat "$work/said" >&2; exit 1; }
}
mkdir "$work/runtime"; cp "$gaucho/runtime/library.gh" "$work/runtime/std.gh"; cp "$gaucho/runtime/host/host.gh" "$work/runtime/host.gh"
# The scheduler is one unit: its files without their module lines, private.gh's declarations first.
for f in private workers fibers actions; do grep -Ev '^(export|import) ' "$gaucho/runtime/$f.gh"; echo; done > "$work/runtime/scheduler.gh"
for p in library:std library:host scheduler:scheduler; do drive "${p%%:*}" "$work/runtime" "${p#*:}.gh"; cp "$work/at/program.o" "$kit/pieces/${p#*:}.o"; done
# ld makes a program's number (LC_UUID) from its files' paths, so the shell-built driver differs in it: compare the next two.
drive build "$work/src" driver.gh; chmod 755 "$work/at/program"; mv -f "$work/at/program" "$work/driver"; drive build "$work/src" driver.gh
cmp "$work/driver" "$work/at/program" || { echo 'install: the driver does not build itself to the same bytes' >&2; exit 1; }
cp "$work/at/program" "$kit/driver"; cp "$tools/gaucho.sh" "$kit/gaucho"; chmod 755 "$kit/driver" "$kit/gaucho"
# gaucho build as one program (native/build.gh), which carries the library and those objects: the driver builds it, then
# it builds itself, which must come out the same bytes.
cp "$tools/native/build.gh" "$work/src/"; bash "$tools/native/kit.sh" "$kit" > "$work/src/kit.gh"; drive build "$work/src" build.gh
cp "$work/at/program" "$kit/build"; chmod 755 "$kit/build"; "$kit/gaucho" build "$work/src/build.gh" -o "$work/again"
cmp "$kit/build" "$work/again" || { echo 'install: gaucho build does not build itself to the same bytes' >&2; exit 1; }
# gaucho breaks, which reads two versions of a module and the files that use it.
cp "$tools/breaks.gh" "$work/src/"; "$kit/gaucho" build "$work/src/breaks.gh" -o "$kit/breaks"
cp "$tools/examples.gh" "$work/src/"; "$kit/gaucho" build "$work/src/examples.gh" -o "$kit/examples"
# gaucho prove and gaucho carry, along two functions that undo each other.
cp "$tools"/{carry,request}.gh "$work/src/"; "$kit/gaucho" build "$work/src/carry.gh" -o "$kit/carry"
# The code store (gaucho add, view, rename, and build NAME from the store).
cp "$tools/codebase.gh" "$work/src/"; cp -R "$tools/docs" "$work/src/docs"; "$kit/gaucho" build "$work/src/codebase.gh" -o "$kit/codebase"
ready=1
