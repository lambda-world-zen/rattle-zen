#!/bin/bash
# Does a receiver's jobs; receiver.sh lays it in the receiver's folder, where the outer layer, launch.sh, starts it with
# an empty environment, a deadline and a limit on what it prints. No Gaucho program starts it. It decides nothing: gaucho/remote/build.gh asks for a job and judges what comes back.
#   summary               count pure answers after expiry and give the oldest completion time
#   kept ROOT             the facts of the build kept under ROOT, or exit 3
#   pieces HASH...        the source objects held here among these, each after a line with its name and size
#   hold HASH OBJECT...   keeps these objects by their names, in objects/, for programs that share them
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
# Only pure answers are disposable. Receipts for effects live outside kept/.
# The receiver serves one job at a time. Hits never touch the completion time.
sweep() {
  perl -MTime::HiRes=stat,time -e '
    use strict;
    my ($max,$age) = (1024,86400);
    if (-e "retention") {
      open my $f, "<", "retention" or die $!;
      <$f> =~ /^([1-9][0-9]{0,8}) ([1-9][0-9]{0,8})$/ or die "bad limits";
      ($max,$age) = ($1,$2);
    }
    my $cut = time() - $age;
    my %when;
    for my $file (glob "kept/*/*/answers/*") {
      next unless $file =~ m{/answers/[0-9a-f]{64}$} && -f $file;
      my $t = (stat $file)[9] // die $!;
      if ($t <= $cut) { unlink $file or die $! }
      else { $when{$file} = $t }
    }
    my @files = sort { $when{$a} <=> $when{$b} || $a cmp $b } keys %when;
    while (@files > $max) { unlink(shift @files) or die $! }
    printf "answers %d since %d", scalar @files, @files ? $when{$files[0]} : 0;
  '
}
[[ $1 == summary || $1 == verify || $2 =~ ^[0-9a-f]{64}$ ]] || exit 2
fresh() { rm -rf jobs; mkdir -p jobs/in jobs/out "$kept"; export TMPDIR=$PWD/jobs; } # what a stopped job left goes too
case $1 in
summary) sweep ;;
kept) [[ -s $kept/$2/facts && -x $kept/$2/program ]] || exit 3; cat "$kept/$2/facts" ;;
pieces) # HASH...: each source object held here, as a line `HASH BYTES` and then its bytes; the node checks them itself
  shift; for h in "$@"; do [[ $h =~ ^[0-9a-f]{64}$ && -f objects/$h ]] || continue; printf '%s %s\n' "$h" "$(wc -c < "objects/$h" | tr -d ' ')"; cat "objects/$h"; done ;;
hold) # HASH OBJECT [HASH OBJECT]...: what the node fetched and found right, kept for the programs to come
  shift; mkdir -p objects; while [[ $# -ge 2 ]]; do [[ $1 =~ ^[0-9a-f]{64}$ ]] || exit 2; printf %s "$2" > "objects/$1.new" && mv "objects/$1.new" "objects/$1"; shift 2; done ;;
verify) fresh; cp -R kit/library jobs/in/library; printf %s "$2" > jobs/in/entry; printf %s "$3" > jobs/in/program; env -i ./verify jobs/in jobs/out ;;
build)
  fresh; printf %s "$4" > jobs/in/program.gh; mkdir jobs/made
  ./kit/gaucho build jobs/in/program.gh -o "$PWD/jobs/made/program" > jobs/log 2>&1 || { tail -c 2000 jobs/log >&2; exit 1; }
  printf %s "$3" > jobs/made/facts; rm -rf "${kept:?}/$2"; mv jobs/made "$kept/$2" ;;
run)
  # For a pure function, its identity and its input name the work: a finished answer is kept and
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
  else sweep >/dev/null
  fi
  if [[ -e $answer ]]; then cat "$answer"; exit 0; fi
  mkdir -p "$at/answers" jobs; echo "$key" >> "$at/started"; code=0
  xxd -r -p <<< "$3" | env -i "$at/program" ${files[@]+"${files[@]}"} --input > "jobs/answer.$$" 2> "jobs/why.$$" || code=$?
  if [[ $code == 0 ]]; then
    rm -f "jobs/why.$$"; touch "jobs/answer.$$"
    mv "jobs/answer.$$" "$answer"
    echo "$key" >> "$at/finished"
    exec 3< "$answer"
    if [[ $params != Files* ]]; then sweep >/dev/null; fi
    cat <&3
  else   # what the program said when it stopped is the caller's own program speaking: its first line, not more
    perl -ne 'print substr($_, 0, 300); exit' "jobs/why.$$"; rm -f "jobs/answer.$$" "jobs/why.$$"; exit 10; fi ;;
*) exit 2 ;;
esac
