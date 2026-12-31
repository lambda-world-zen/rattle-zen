#!/bin/bash
# The refusal checks of the gaucho command, on an Apple silicon Mac: bash check.sh KIT/gaucho, the command of a kit that
# gaucho/tools/install.sh made; without it, for the score run until that hands one over, lang/gaucho, which needs Rust. make.gh writes the cases,
# this runs the gaucho command on each and saves what came back, judge.gh judges. Prints one JSON line for each of
# nounsafe, nonull and noenv, and what core's cases gave. Exit 0 only when judge.gh says every case is as it must be.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../.." && pwd); export LC_ALL=C
gaucho=${1:-$root/lang/gaucho}; own=; [[ -z ${1:-} ]] || { own=$(cd "$(dirname "$1")" && pwd -P); gaucho=$own/$(basename "$1"); }; began=$SECONDS
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/refusals.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT
mkdir "$work/cases" "$work/none" "$work/out"
"$gaucho" run "$here/make.gh" --files "$work/none" "$work/cases" > "$work/make.said" || { cat "$work/make.said"; exit 1; }
! grep -q '^FAIL' "$work/make.said" || { cat "$work/make.said"; exit 1; }
cd "$work/cases"

# Saves what one command gave: NAME COMMAND...
saved() { local name=$1; shift; local code=0; "$@" > "$name.out" 2> "$name.err" || code=$?; echo $code > "$name.code"; }
one() { # NAME VERB
  if [[ $2 = build ]]; then
    saved "$1" "$gaucho" build "$1.gh" -o "$1.bin"; if [[ -e $1.bin ]]; then echo yes; else echo no; fi > "$1.made"
  else saved "$1" "$gaucho" "$2" "$1.gh"; fi
}
export gaucho; export -f saved one
awk '{print $1, $2}' plan | xargs -n 2 -P 4 bash -c 'one "$0" "$1"'

# Programs that are already files, with what they must print: NAME KIND SUITE. Those with the older name .rz are copied as
# .gh, the only name the command takes.
as_gh() { cp "$1" "$2.gh"; }
listed() { echo "$1 run $2 $3" >> plan; }
# nonull: absence.gh, a value that may be missing. It is listed after the refusals of its suite.
printf '0\n99\nmissing\nnull\n2\n' > nonull-absence.want; cp "$here/absence.gh" nonull-absence.gh; saved nonull-absence "$gaucho" run nonull-absence.gh; listed nonull-absence exact nonull
# core: its examples and the nonull proof's defaults, each with the .out beside it.
for source in "$root"/lang/compiler/core/examples/*.rz "$root/lang/compiler/proof/nonull/programs/defaults.rz"; do
  name=core-$(basename "$source" .rz); cp "${source%.rz}.out" "$name.want"; as_gh "$source" "$name"; saved "$name" "$gaucho" run "$name.gh"; listed "$name" exact core
done

# noenv: the program with typed settings, built and run; a witness that sees the environment it is started with; and the
# witness put in place of the program the command builds, so that the command's own way of starting it is seen.
as_gh "$root/lang/compiler/noenv/settings.rz" settings; settings=$work/cases/settings.gh
printf '#include <stdlib.h>\nint main(int argc, char **argv, char **envp) {\n  if (getenv("RZ_SYNTHETIC_MARKER")) return 7;\n  return argc == 1 && envp && !*envp ? 0 : 8;\n}\n' |
  env -i PATH=/usr/bin:/bin TMPDIR="$work" HOME="$work" /usr/bin/cc -x c - -o "$work/witness"
export RZ_SYNTHETIC_MARKER=synthetic
"$gaucho" build "$settings" -o "$work/settings"
printf '7' > noenv-seen.want; saved noenv-seen "$work/witness"; listed noenv-seen code noenv
printf '0' > noenv-empty.want; saved noenv-empty env -i "$work/witness"; listed noenv-empty code noenv
printf '42\ngetenv is text\n' > noenv-app.want; saved noenv-app env -i "$work/settings"; listed noenv-app exact noenv
cp noenv-app.want noenv-driver.want; saved noenv-driver "$gaucho" run "$settings"; listed noenv-driver exact noenv
# The kit of our own command keeps the program that builds as `driver`: a copy of the kit whose driver hands over the witness.
if [[ -n $own ]]; then
  fake=$work/fakes; mkdir "$fake"; for f in "$own"/*; do ln -s "$f" "$fake/"; done; rm "$fake/driver" "$fake/gaucho"; cp "$gaucho" "$fake/gaucho"
  printf '#!/bin/bash\nset -eu\n/bin/cp "$(dirname "$0")/../witness" "$2/program"\n: > "$2/done"\n' > "$fake/driver"; chmod 700 "$fake/driver"
  echo 1 > kits; : > noenv-faked.want; saved noenv-faked "$fake/gaucho" run "$settings"; listed noenv-faked exact noenv
else
kit=${GAUCHO_HOME:-${RZ_HOME:-$HOME/Library/Caches/rattle-zen/mac-v2}}; kit=$(cd "$kit" && pwd -P); mkdir "$work/fakes"; kits=0
for installed in "$kit"/gaucho-*/gaucho; do
  [[ -f $installed ]] || continue
  fake=$work/fakes/$(basename "$(dirname "$installed")"); mkdir "$fake"; ln -s "$(dirname "$installed")/rattle-aarch64-macos" "$fake/rattle-aarch64-macos"
  printf '#!/bin/bash\nset -eu\ntest -z "${RZ_SYNTHETIC_MARKER+x}"\ntest "$3" = -o\n/bin/cp "$(dirname "$0")/../../witness" "$4"\n' > "$fake/gaucho"; chmod 700 "$fake/gaucho"
  kits=$((kits + 1))
done
echo $kits > kits
: > noenv-faked.want; saved noenv-faked env GAUCHO_HOME="$work/fakes" "$gaucho" run "$settings"; listed noenv-faked exact noenv
fi

"$gaucho" run "$here/judge.gh" --files "$work/cases" "$work/out" > "$work/verdict" || { cat "$work/verdict"; echo "judge.gh did not finish"; exit 1; }
cat "$work/verdict"
echo "ended in $((SECONDS - began)) s"
[[ $(tail -1 "$work/verdict") == 'verdict ok' ]]
