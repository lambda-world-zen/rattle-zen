#!/bin/bash
# Stage-one host bridge. SOURCE is a folder with library/ and job ("object PATH").
# What a program needs besides itself (the library, the grants, the Io scheduler) is read from its own symbols. Those
# three objects are made by the same compiler from gaucho/runtime, once, and kept in STAGE_ONE.objects.
set -euo pipefail
export LC_ALL=C
[[ $# == 3 && $(uname -sm) == 'Darwin arm64' ]] || {
  echo 'usage on Apple silicon: build.sh STAGE_ONE SOURCE NEW_EXECUTABLE' >&2; exit 2
}
dest=$3
case "$dest" in
  *.[aA][pP][pP]|*/) echo "choose a file name outside the .app bundle convention" >&2; exit 1 ;;
esac
[[ $dest == /* ]] || dest=$PWD/$dest
[[ ! -e $dest && ! -L $dest ]] || { echo "output already exists" >&2; exit 1; }
runtime=$(cd "$(dirname "$0")/../../runtime" && pwd)
work=$(mktemp -d "$(dirname "$dest")/.gaucho.XXXXXX")
trap 'rm -rf "$work"' EXIT
emitted() { # STAGE_ONE SOURCE OBJECT
  local out; out=$(mktemp -d "$work/out.XXXXXX")
  env -i "$1" "$2" "$out" >&2
  [[ $(cat "$out/verdict") == ok ]] || return 1
  local hex=$out/object.hex
  [[ -s $hex ]] && [[ -f $hex ]] || { echo "compiler did not emit an object" >&2; return 1; }
  if grep -q '[^0-9a-f]' "$hex"; then echo "invalid object encoding" >&2; return 1; fi
  xxd -r -p "$hex" > "$3"
  [[ $(stat -f %z "$hex") == $((2 * $(stat -f %z "$3"))) ]] || return 1
}
joined() { # the scheduler is one unit: its files without their module lines, private.gh's declarations first
  local f; for f in private workers fibers actions; do grep -Ev '^(export|import) ' "$runtime/$f.gh"; echo; done
}
kept=$1.objects; mkdir -p "$kept"
stock() { # NAME VERB
  [[ ! -s $kept/$1.o ]] || return 0
  local in=$work/$1; mkdir "$in"; cp -R "$source/library" "$in/library"
  case $1 in std) cp "$runtime/library.gh" "$in/unit.gh" ;; host) cp "$runtime/host/host.gh" "$in/unit.gh" ;; scheduler) joined > "$in/unit.gh" ;; esac
  echo "$2 unit.gh" > "$in/job"; emitted "$stage" "$in" "$work/$1.o" || { echo "the $1 object does not build" >&2; return 1; }
  mv "$work/$1.o" "$kept/$1.o"
}
stage=$1; source=$2
# The compiler's own sources import std.*: the library's modules stand beside them, laid here when the caller did not.
if [[ -e $source/syntax/tree.gh && ! -e $source/std ]]; then
  mkdir "$work/laid"; cp -R "$source/." "$work/laid/"; cp -R "$runtime/../std" "$work/laid/std"; source=$work/laid
fi
emitted "$stage" "$source" "$work/program.o"
names() { nm "$1" "$2" | sort -u; }
# A program that calls macOS alone needs none of the three.
if names -uj "$work/program.o" | grep -Ev '^_(abort|calloc|free|malloc|memcmp|memcpy|realloc|sigaction|sigaltstack|write)$' > "$work/asks"; then
  stock std library & a=$!; stock host library & b=$!; stock scheduler scheduler & c=$!
  wait $a; wait $b; wait $c
fi
objects=("$work/program.o"); : > "$work/defined"; names -Uj "$work/program.o" > "$work/own"
changed=1
while [[ $changed == 1 ]]; do
  changed=0
  for o in "${objects[@]}"; do names -uj "$o"; done | sort -u > "$work/wanted"
  for n in std host scheduler; do
    [[ -s $kept/$n.o && " ${objects[*]} " != *" $kept/$n.o "* ]] || continue
    names -Uj "$kept/$n.o" > "$work/offer"
    [[ -n $(comm -12 "$work/wanted" "$work/offer") ]] || continue
    objects+=("$kept/$n.o"); cat "$work/offer" >> "$work/defined"; changed=1
  done
done
[[ -z $(sort "$work/own" "$work/defined" | uniq -d) ]] || { echo "defined twice: $(sort "$work/own" "$work/defined" | uniq -d | head -3 | tr '\n' ' ')" >&2; exit 1; }
sdk=$(xcrun --sdk macosx --show-sdk-path)
version=$(xcrun --sdk macosx --show-sdk-version)
bin=$work/program
xcrun ld -arch arm64 -platform_version macos 13.0 "$version" -syslibroot "$sdk" \
  -no_adhoc_codesign "${objects[@]}" -lSystem -o "$bin"
codesign --sign - --timestamp=none "$bin"
codesign --verify --strict "$bin"
codesign -dv "$bin" 2>&1 | grep -x 'Signature=adhoc' >/dev/null
[[ $(lipo -archs "$bin") == arm64 ]]
[[ $(otool -L "$bin" | awk 'NR>1 {print $1}') == /usr/lib/libSystem.B.dylib ]]
allowed='abort|calloc|free|malloc|memcmp|memcpy|realloc|sigaction|sigaltstack|write'
[[ " ${objects[*]} " != *"/host.o "* ]] || allowed+='|clock_gettime_nsec_np|_NSGetArgc|_NSGetArgv|__error|close|closedir|fcntl|fdopendir|fstat|getpid|linkat|mkdirat|openat|poll|pread|read|readdir|renameat|signal|unlinkat|socket|bind|listen|accept|connect|setsockopt|getsockopt|kqueue|kevent'
[[ " ${objects[*]} " != *"/scheduler.o "* ]] || allowed+='|_exit|clock_gettime_nsec_np|dispatch_release|dispatch_semaphore_(create|signal|wait)|dispatch_time|pthread_(create|join|sigmask)|sched_yield|signal|sigpending'
nm -uj "$bin" | grep -Ev "^_($allowed)\$" | sed 's/^/unexpected import /' > "$work/bad" || true
# Besides the program's own names only those of the objects it was linked with.
grep -Ev '^(_main|_gh_(apply|new|stop|stops|begun|deep|deeps|full|fulls|chunk|large|block|widen|zeroed|keep|drop|free|mask|boxes|share|clear|open|take|part|ainc|adec|fence|rest|lock|unlock|refill|give|shelve|system|table|reclaim|retake|space|round|once|held|hold|hold_plain|settle|seen|tell)|_gh[0-9]+(_apply[0-9]+)?|_gtext_(of_[0-9a-fA-F]*|join[3-7]?|grow[2-7]|boundary|splice|owned|room|same|say|say_nat|show|has|part|look|from|sum|least|greatest|total|lowest|highest))$' "$work/own" | sed 's/^/unexpected definition /' >> "$work/bad" || true
# names already sorts under LC_ALL=C. Compare both lists in one pass.
echo __mh_execute_header >> "$work/defined"
sort -u "$work/own" "$work/defined" > "$work/known"
names -Uj "$bin" | comm -23 - "$work/known" | sed 's/^/unexpected definition /' >> "$work/bad"
[[ ! -s $work/bad ]] || { cat "$work/bad" >&2; exit 1; }
ln "$bin" "$dest"
