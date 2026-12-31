#!/bin/bash
# Does a receiver's jobs; receiver.sh lays it in the receiver's folder, where the outer layer, launch.sh, starts it with
# an empty environment, a deadline and a limit on what it prints. No Gaucho program starts it. It decides nothing: gaucho/remote/build.gh asks for a job and judges what comes back.
#   kept ROOT             the facts of the build kept under ROOT, or exit 3
#   verify ENTRY PROGRAM  what verify.gh prints of the program's text
#   build ROOT FACTS TEXT builds TEXT with this folder's compiler and keeps it with FACTS under ROOT
#   run ROOT HEX          runs that build on these bytes, with an empty environment and nothing lent but its input;
#                         an answer once finished is kept and given again without a run
# A step whose type says that it touches files is run only where the receiver's owner made the folders world/in, which it
# reads, and world/out, where it writes; without them it is refused (8). It is kept by its asking, in requests/NUMBER:
#   with a Request    the number the caller made: the kept answer is given again; other work under it is refused (5); one
#                     that was started and left no answer is not run again (6)
#   without one       two askings with one input cannot be told apart, so the second is refused (7)
# One receiver a folder. Builds are kept under the version receiver.sh gave the compiler, library and driver.
set -euo pipefail
export LC_ALL=C PATH=/usr/bin:/bin:/usr/sbin:/sbin
kept=$PWD/kept/$(cat version)
[[ $1 == verify || $2 =~ ^[0-9a-f]{64}$ ]] || exit 2
fresh() { rm -rf jobs; mkdir -p jobs/in jobs/out "$kept"; export TMPDIR=$PWD/jobs; } # what a stopped job left goes too
case $1 in
kept) [[ -s $kept/$2/facts && -x $kept/$2/program ]] || exit 3; cat "$kept/$2/facts" ;;
verify) fresh; cp -R kit/library jobs/in/library; printf %s "$2" > jobs/in/entry; printf %s "$3" > jobs/in/program; env -i ./verify jobs/in jobs/out ;;
build)
  fresh; printf %s "$4" > jobs/in/program.gh; mkdir jobs/made
  ./kit/gaucho build jobs/in/program.gh -o "$PWD/jobs/made/program" > jobs/log 2>&1 || { tail -c 2000 jobs/log >&2; exit 1; }
  printf %s "$3" > jobs/made/facts; rm -rf "${kept:?}/$2"; mv jobs/made "$kept/$2" ;;
run)
  # A function that runs here is pure, so its identity and its input name the work: a finished answer is kept and
  # given back when the same is asked again, without a second run. The answer appears whole or not at all.
  at=$kept/$2; key=$(printf %s "$3" | shasum -a 256 | cut -c1-64); answer=$at/answers/$key; files=()
  params=$(sed -n 2p "$at/facts")
  if [[ $params == Files* ]]; then
    [[ -d world/in && -d world/out ]] || exit 8
    files=("$PWD/world/in" "$PWD/world/out"); work="$2 $key"; number=once-$(printf %s "$work" | shasum -a 256 | cut -c1-32)
    if [[ $params == "Files Request "* ]]; then   # the first field: a length in four bytes, then the number in text
      [[ ${3:0:8} == 00000020 && ${3:8:64} =~ ^(3[0-9]|6[1-6]){32}$ ]] || exit 9
      number=$(xxd -r -p <<< "${3:8:64}")
    fi
    answer=requests/$number/answer; mkdir -p requests
    if mkdir "requests/$number" 2> /dev/null; then echo "$work" > "requests/$number/work"
    elif [[ $number == once-* ]]; then exit 7
    elif [[ ! -s requests/$number/work ]]; then exit 6
    elif [[ $(cat "requests/$number/work") != "$work" ]]; then exit 5
    elif [[ ! -e $answer ]]; then exit 6; fi
  fi
  if [[ -e $answer ]]; then cat "$answer"; exit 0; fi
  mkdir -p "$at/answers" jobs; echo "$key" >> "$at/started"; code=0
  xxd -r -p <<< "$3" | env -i "$at/program" ${files[@]+"${files[@]}"} --input > "jobs/answer.$$" || code=$?
  if [[ $code == 0 ]]; then echo "$key" >> "$at/finished"; mv "jobs/answer.$$" "$answer"; cat "$answer"
  else cat "jobs/answer.$$"; rm -f "jobs/answer.$$"; exit 1; fi ;;
*) exit 2 ;;
esac
