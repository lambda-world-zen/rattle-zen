#!/bin/bash
# Does a receiver's jobs; receiver.sh lays it in the receiver's folder, where the outer layer, launch.sh, starts it with
# an empty environment, a deadline and a limit on what it prints. No Gaucho program starts it. It decides nothing: gaucho/remote/build.gh asks for a job and judges what comes back.
#   kept ROOT             the facts of the build kept under ROOT, or exit 3
#   verify ENTRY PROGRAM  what verify.gh prints of the program's text
#   build ROOT FACTS TEXT builds TEXT with this folder's compiler and keeps it with FACTS under ROOT
#   run ROOT HEX          runs that build on these bytes, with an empty environment and nothing lent but its input
# One receiver a folder. Builds are kept under the version receiver.sh gave the compiler, library and driver.
set -euo pipefail
export LC_ALL=C PATH=/usr/bin:/bin:/usr/sbin:/sbin
kept=$PWD/kept/$(cat version)
[[ $1 == verify || $2 =~ ^[0-9a-f]{64}$ ]] || exit 2
fresh() { rm -rf jobs; mkdir -p jobs/in jobs/out "$kept"; export TMPDIR=$PWD/jobs; cp -R library jobs/in/library; } # what a stopped job left goes too
case $1 in
kept) [[ -s $kept/$2/facts && -x $kept/$2/program ]] || exit 3; cat "$kept/$2/facts" ;;
verify) fresh; printf %s "$2" > jobs/in/entry; printf %s "$3" > jobs/in/program; env -i ./verify jobs/in jobs/out ;;
build)
  fresh; printf %s "$4" > jobs/in/program.gh; echo 'object program.gh' > jobs/in/job; mkdir jobs/made
  bash gaucho/compiler/macho/build.sh "$PWD/compiler" jobs/in "$PWD/jobs/made/program" > jobs/log 2>&1 || { tail -c 2000 jobs/log >&2; exit 1; }
  printf %s "$3" > jobs/made/facts; rm -rf "${kept:?}/$2"; mv jobs/made "$kept/$2" ;;
run) xxd -r -p <<< "$3" | env -i "$kept/$2/program" --input ;;
*) exit 2 ;;
esac
