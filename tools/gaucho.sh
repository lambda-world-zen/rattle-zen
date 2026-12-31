#!/bin/bash
# The gaucho command. It only makes a work folder, starts the programs of its kit and hands over what they made; the
# building is driver.gh's, a Gaucho program. No Python, no Rust.
#   gaucho check|emit FILE.gh        gaucho build FILE.gh [-o OUT]        gaucho test LIST
#   gaucho run FILE.gh [--files SOURCE OUTPUT] [--program /PATH]... [--input] [--listen PORT] [--connect A.B.C.D:PORT]
# test runs from the folder the list's paths start in; each line is PROGRAM SAVED_OUTPUT [FOLDER_TO_LEND]. run lends the program only what its options name. The kit is this file's folder, made by install.sh.
set -euo pipefail
export LC_ALL=C PATH=/usr/bin:/bin:/usr/sbin:/sbin
kit=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)
usage() { sed -n '4,5s/^#   //p' "${BASH_SOURCE[0]}" >&2; exit 64; }
[[ $# -ge 2 ]] || usage
verb=$1; file=$2; shift 2
case $verb in check|emit|build|run|test) ;; *) usage ;; esac
[[ $verb == test && -f $file && $file != /* || $file == *.gh && -f $file ]] || { echo "gaucho: $file is not a .gh file here" >&2; exit 66; }
folder=$(cd "$(dirname "$file")" && pwd -P); name=$(basename "$file"); out=${name%.gh}; [[ $verb != test ]] || { folder=$(pwd -P); name=$file; }; files=(); programs=(); lent=()
while [[ $# -gt 0 ]]; do case $verb:$1 in
  build:-o) out=${2:?}; shift 2 ;;
  run:--files) files=("$(cd "${2:?}" && pwd -P)" "$(cd "${3:?}" && pwd -P)"); shift 3 ;;
  run:--program) [[ ${2:?} == /* ]] || { echo "gaucho: a lent program is named by its whole path" >&2; exit 64; }; programs+=(--program "$2"); shift 2 ;;
  run:--input) lent+=(--input); shift ;;
  run:--listen|run:--connect) lent+=("$1" "${2:?}"); shift 2 ;;
  *) usage ;; esac; done
if [[ $verb == build ]]; then
  case $out in */|*.[aA][pP][pP]) echo "gaucho: choose a file name, and not one ending in .app: macOS stops such a program at launch" >&2; exit 64 ;; esac
  [[ ! -d $out ]] || { echo "gaucho: $out is a folder" >&2; exit 64; }
fi
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT
mkdir "$work/in" "$work/out" "$work/pieces" "$work/empty" "$work/written"; cp -R "$kit/library" "$work/in/library"; cp "$kit"/pieces/*.o "$work/pieces/"; cp "$kit/sdk" "$work/sdk"
[[ $verb == run ]] && asked=build || asked=$verb
printf '%s %s\n' "$asked" "$name" > "$work/request"
"$kit/launch" --program "$kit/compiler" --program "$(cat "$kit/ld")" --program /usr/bin/codesign --program "$work/program" "$work" "$kit/driver" "$folder" "$work" > "$work/said" || true
if [[ ! -e $work/done ]]; then cat "$work/said" >&2; exit 1; fi
cat "$work/said"
case $verb in
build) cp "$work/program" "$out.part.$$"; mv -f "$out.part.$$" "$out" ;;
run)
  if [[ ${#programs[@]} -gt 0 ]]; then
    "$kit/launch" "${programs[@]}" "${files[1]:-$work/empty}" "$work/program" ${files[@]+"${files[@]}"} ${lent[@]+"${lent[@]}"}
  else env -i "$work/program" ${files[@]+"${files[@]}"} ${lent[@]+"${lent[@]}"}; fi ;;
esac
