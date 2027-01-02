#!/bin/bash
# The gaucho command. build is one Gaucho program of its kit (native/build.gh) and nothing else is started for it: this
# script only reads the command line, in bash's own words. The others make a work folder and start driver.gh, a Gaucho
# program too, and the program built. No Python, no Rust.
#   gaucho check|emit FILE.gh        gaucho build FILE.gh [-o OUT]        gaucho test LIST
#   gaucho structures FILE.gh     which structure the build picks for each map and set, and why; nothing is written
#       build and structures take --record RECORD: what an earlier run counted decides in place of the steps in the code
#       build takes --counting: the program counts, and writes that record to standard error when it ends
#   check, emit, build, run, structures and test take --syntax braces,no-tuples: what forms of syntax the program may
#       use, over what its files say and the file gaucho.syntax beside it
#   gaucho explain WORD     the lesson an error names
#   gaucho breaks OLD.gh NEW.gh FILE.gh...     every place in the files that a change of a module breaks
#   gaucho add FILE.gh [as MODULE] [--syntax FORMS]     gaucho view NAME[@N]     gaucho rename OLD NEW     gaucho build NAME [-o OUT]
#       the code store of this folder, .gaucho/store: functions kept by what they are, names as labels over them
#   gaucho prove FILE.gh NAMES PROOF.antt -o FOLDER     what has to be proved for two functions to undo each other
#   gaucho prove FILE.gh NAMES PROOF.antt --accepted RECEIPT     once it is proved: the equivalence goes into that code store
#   gaucho carry FILE.gh FORWARD BACKWARD WHAT...     along it: an instance by its CLASS, a function as NAME=NEW; the Gaucho is said
#   gaucho run FILE.gh [--files SOURCE OUTPUT] [--input] [--listen [A.B.C.D:]PORT] [--connect A.B.C.D:PORT]
# test runs from the folder the list's paths start in; each line is PROGRAM SAVED_OUTPUT [FOLDER_TO_LEND]. run lends the program only what its options name; --listen PORT is loopback, with an address before it that address of this machine. The kit is this file's folder, made by install.sh.
set -euo pipefail
export LC_ALL=C PATH=/usr/bin:/bin:/usr/sbin:/sbin
parted() { if [[ $1 == */* ]]; then dir=${1%/*}; base=${1##*/}; dir=${dir:-/}; else dir=.; base=$1; fi; } # PATH: its folder and its name
real() { at=$(cd "$1" && pwd -P && echo .); at=${at%$'\n.'}; } # FOLDER: where it really is; the dot keeps a name that ends in a new line
parted "${BASH_SOURCE[0]}"; kit=$(cd "$dir" && pwd -P)
beside() { # FILE.gh: a plugin, named beside the program; it stands in the program's folder or below it, and is its module
  [[ -f $1 ]] || { echo "gaucho: $1 is not a .gh file here" >&2; exit 66; }
  parted "$1"; real "$dir"; local whole=$at/$base; whole=${whole//\/\//\/}
  local part=${whole#"$folder"/}
  [[ $part != "$whole" && ${part%.gh} != *.* && $part != *$'\n'* ]] || { echo "gaucho: a file named beside $file stands in its folder or below, with no dot in its name: $1" >&2; exit 66; }
  name=$name//$part; }
usage() {
  echo 'gaucho check|emit FILE.gh        gaucho build FILE.gh [-o OUT]        gaucho test LIST' >&2
  echo 'gaucho test [LIST|FILE.gh]        gaucho test --replay FILE.gh LINE CHOICES' >&2
  echo 'gaucho structures FILE.gh        which structure the build picks for each map and set, and why' >&2
  echo 'build and structures take --record RECORD: an earlier run of the program decides which structure' >&2
  echo 'build FILE.gh --counting makes the program that writes such a record, to standard error when it ends: ./app 2> RECORD' >&2
  echo 'check, emit, build, run, structures and test take --syntax braces,no-tuples: forms allowed or refused, over what the files and gaucho.syntax beside them say' >&2
  echo 'check, emit, build and run take plugins after FILE.gh: gaucho build app.gh greet.gh shout.gh' >&2
  echo 'gaucho breaks OLD.gh NEW.gh FILE.gh...   what the change breaks, from the folder the imports start in' >&2
  echo 'gaucho add FILE.gh [as MODULE] [--syntax FORMS]   gaucho view NAME[@N]   gaucho rename OLD NEW   gaucho build NAME [-o OUT]   the code store, .gaucho/store here' >&2
  echo 'gaucho prove FILE.gh NAMES PROOF.antt -o FOLDER|--accepted RECEIPT   gaucho carry FILE.gh FORWARD BACKWARD CLASS|NAME=NEW...   along two functions that undo each other' >&2
  echo 'gaucho run FILE.gh [--files SOURCE OUTPUT] [--input] [--listen [A.B.C.D:]PORT] [--connect A.B.C.D:PORT]' >&2; exit 64; }
given= # the folder of the program as it was written on the command line
placed() { # An error, its places named from where the command runs: the driver knows only the program's folder.
  local line place='^( *--> )(.*)(:[0-9]+:[0-9]+)$'; while IFS= read -r line || [[ -n $line ]]; do
    if [[ -n $given && $line =~ $place && -f $given${BASH_REMATCH[2]} ]]; then line=${BASH_REMATCH[1]}$given${BASH_REMATCH[2]}${BASH_REMATCH[3]}; fi
    printf '%s\n' "$line"; done; }
selection=
if [[ $# == 1 && $1 == test ]]; then set -- test tests; fi
if [[ $# -ge 2 && $1 == test && $2 == --replay ]]; then
  [[ $# == 5 && $3 == *.gh && $4 =~ ^[0-9]+$ && ( $5 == once || $5 =~ ^[0-9,-]+$ ) ]] || usage
  selection=" $4 $5"
  set -- test "$3"
fi
[[ $# -ge 2 ]] || usage
if [[ $1 == explain ]]; then
  [[ $2 != *[!a-z-]* && -f $kit/learn/$2.md ]] || { echo "gaucho: there is no lesson called $2. There are:" >&2; (cd "$kit/learn" && for f in *.md; do echo "  ${f%.md}"; done) >&2; exit 66; }
  exec /bin/cat "$kit/learn/$2.md"
fi
if [[ $1 == breaks ]]; then # OLD.gh may stand anywhere; the others stand here or below, and NEW.gh is the module by its path
  [[ $# -ge 4 ]] || usage
  shift; for f; do [[ $f == *.gh && -f $f && $f != *$'\n'* ]] || { echo "gaucho: $f is not a .gh file here" >&2; exit 66; }; done
  old=$1; shift; asked=(); for f; do f=${f#./}
    [[ $f != /* && /$f/ != */../* ]] || { echo "gaucho: start it in the folder the imports start in, and name $f from there" >&2; exit 66; }; asked+=("$f"); done
  work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT
  cp "$old" "$work/old.gh"; printf '%s\n' "${asked[@]}" > "$work/request"
  said=$("$kit/breaks" "$(pwd -P)" "$work")
  [[ $said != error:* ]] || { printf '%s\n' "$said" >&2; exit 1; }
  printf '%s\n' "$said"; exit 0
fi
if [[ $1 == prove || $1 == carry ]]; then
  verb=$1; [[ $# -ge 5 && ( $verb == carry || ( $# == 6 && ( $5 == -o || $5 == --accepted ) ) ) ]] || usage
  [[ $2 == *.gh && -f $2 ]] || { echo "gaucho: $2 is not a .gh file here" >&2; exit 66; }
  work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT; mkdir "$work/in"; cp -R "$kit/library" "$work/in/library"
  parted "$2"; cp "$2" "$work/in/program.gh"; cp -R "$dir" "$work/in/files"; into=$(pwd -P)/.gaucho/store # the files it imports stand beside it
  if [[ $verb == carry ]]; then shift 2; printf '%s\n' "$@" > "$work/in/names"
  else
    for f in "$3" "$4"; do [[ -f $f ]] || { echo "gaucho: there is no file $f" >&2; exit 66; }; done; cp "$3" "$work/in/names"; cp "$4" "$work/in/proof"
    if [[ $5 == -o ]]; then verb=ask into=$6; else verb=accept; [[ -f $6 ]] || { echo "gaucho: there is no receipt $6" >&2; exit 66; }; cp "$6" "$work/in/receipt"; fi
  fi
  printf %s "$verb" > "$work/in/verb"; mkdir -p "$into"; said=$("$kit/carry" "$work/in" "$into")
  [[ $said != refused:* ]] || { printf 'gaucho: %s\n' "${said#refused: }" >&2; exit 1; }
  printf '%s\n' "$said"; exit 0
fi
plain() { [[ $1 =~ ^[A-Za-z][A-Za-z0-9_.]*(@[0-9]+)?$ ]]; } # a name in the store
if [[ $1 == add || $1 == view || $1 == rename || ( $1 == build && -d .gaucho/store && ! -e $2 ) ]] && { [[ $1 == add ]] || plain "$2"; }; then
  verb=$1; shift; store=$(pwd -P)/.gaucho/store; out=
  work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT; mkdir "$work/in"; cp -R "$kit/library" "$work/in/library"
  case $verb in
  add) if [[ $# -ge 3 && ${*: -2:1} == --syntax ]]; then [[ ${!#} =~ ^[a-z-]+(,[a-z-]+)*$ ]] || usage; printf %s "${!#}" > "$work/in/syntax"; set -- "${@:1:$#-2}"; fi
    [[ $# == 1 || ( $# == 3 && $2 == as ) ]] || usage
    [[ $1 == *.gh && -f $1 ]] || { echo "gaucho: $1 is not a .gh file here" >&2; exit 66; }
    parted "$1"; cp "$1" "$work/in/program"; cp -R "$dir" "$work/in/files"; printf add > "$work/in/verb" # the files it imports stand beside it
    [[ $# == 1 ]] || { plain "$3" && [[ $3 != *@* ]] || usage; printf %s "$3" > "$work/in/module"; } ;;
  view) [[ $# == 1 ]] || usage; printf view > "$work/in/verb"; printf %s "$1" > "$work/in/name" ;;
  rename) [[ $# == 2 ]] && plain "$2" && [[ $1$2 != *@* ]] || usage; printf rename > "$work/in/verb"; printf %s "$1" > "$work/in/name"; printf %s "$2" > "$work/in/new" ;;
  build) [[ $# == 1 || ( $# == 3 && $2 == -o ) ]] && [[ $1 != *[.@]* ]] || usage; out=${3:-$1}; printf write > "$work/in/verb"; printf %s "$1" > "$work/in/name" ;;
  esac
  mkdir -p "$store"; said=$("$kit/codebase" "$work/in" "$store")
  [[ $said != refused:* ]] || { printf 'gaucho: %s\n' "${said#refused: }" >&2; exit 1; }
  [[ $verb == build ]] || { printf '%s\n' "$said"; exit 0; }
  printf '%s\n' "$said" > "$work/$1.gh"; "$kit/gaucho" build "$work/$1.gh" -o "$out"; exit
fi
verb=$1; file=$2; shift 2
case $verb in check|emit|build|structures|run|test) ;; *) usage ;; esac
[[ $verb == test && -f $file && $file != /* || $file == *.gh && -f $file ]] || { echo "gaucho: $file is not a .gh file here" >&2; exit 66; }
parted "$file"; [[ $file != */* ]] || given=${dir%/}/; real "$dir"; folder=$at; name=$base; out=${name%.gh}; [[ $verb != test ]] || { folder=$(pwd -P); name=$file; }; files=(); lent=(); record=; syntax=; counting=
while [[ $# -gt 0 ]]; do case $verb:$1 in
  build:-o) out=${2:?}; shift 2 ;;
  *:--syntax) [[ ${2:-} =~ ^[a-z-]+(,[a-z-]+)*$ ]] || usage; syntax=${syntax:+$syntax,}$2; shift 2 ;;
  build:--counting) counting=1; shift ;;
  build:--record|structures:--record) record=${2:?}; [[ -f $record ]] || { echo "gaucho: there is no record $record" >&2; exit 66; }; shift 2 ;;
  check:*.gh|emit:*.gh|build:*.gh|structures:*.gh|run:*.gh) beside "$1"; shift ;;
  run:--files) files=("$(cd "${2:?}" && pwd -P)" "$(cd "${3:?}" && pwd -P)"); shift 3 ;;
  run:--program) echo 'gaucho: --program is gone: a Gaucho program starts no other program' >&2; exit 64 ;;
  run:--input) lent+=(--input); shift ;;
  run:--listen|run:--connect) lent+=("$1" "${2:?}"); shift 2 ;;
  *) usage ;; esac; done
recorded() { local t; [[ -z $counting ]] || printf 'c0\n'; [[ -z $syntax ]] || printf 's%s\n%s' "${#syntax}" "$syntax"; [[ -z $record ]] || { t=$(cat "$record" && echo .); t=${t%.}; printf 'r%s\n%s' "${#t}" "$t"; }; } # before the request: whether the program counts, what is said of syntax and the record, each with its length
if [[ $verb == build ]]; then
  case $out in */|*.[aA][pP][pP]) echo "gaucho: choose a file name, and not one ending in .app: macOS stops such a program at launch" >&2; exit 64 ;; esac
  [[ ! -d $out ]] || { echo "gaucho: $out is a folder" >&2; exit 64; }
  [[ ! $out -ef $file ]] || { echo "gaucho: $out is the source itself" >&2; exit 64; }
  parted "$out"; [[ -d $dir ]] || { echo "gaucho: there is no folder $dir" >&2; exit 66; }
  real "$dir"; said=$({ recorded; printf '%s\n%s%s\n' "${#name}" "$name" "$base"; } | "$kit/build" "$folder" "$at" --input) || : # a pipe: bash keeps a here-string in a file of the system's
  case $said in built) ;; built$'\n'*) printf '%s\n' "${said#*$'\n'}" ;; *) printf '%s\n' "$said" | placed >&2; exit 1 ;; esac # which plugins are in
  exit 0
fi
if [[ $verb == structures ]]; then # the build's own request with no name to write to: it says what it would pick and writes nothing
  work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT
  said=$({ recorded; printf '%s\n%s\n' "${#name}" "$name"; } | "$kit/build" "$folder" "$work" --input) || :
  case $said in structures) ;; structures$'\n'*) printf '%s\n' "${said#*$'\n'}" ;; *) printf '%s\n' "$said" | placed >&2; exit 1 ;; esac
  exit 0
fi
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT
mkdir "$work/in" "$work/out" "$work/pieces" "$work/written"; cp -R "$kit/library" "$work/in/library"; cp "$kit"/pieces/*.o "$work/pieces/"; [[ -z $syntax ]] || printf %s "$syntax" > "$work/in/syntax"
drive() {
  printf '%s %s\n' "$1" "$2" > "$work/request"
  "$kit/driver" "$folder" "$work" && [[ -f $work/done ]]
}
# Keep the cache outside the source grant. Publish a checksum and the complete
# verdict together, after a normal exit. An unreadable entry is a miss.
digest() {
  local result
  result=$(shasum -a 256 < "$1") || return 1
  printf '%s' "${result%% *}"
}
cached_result() {
  local sum
  [[ -f $entry ]] || return 1
  IFS= read -r sum < "$entry" || return 1
  tail -n +2 "$entry" > "$work/actual" || return 1
  [[ -s $work/actual && $sum == "$key $(digest "$work/actual")" ]]
}
save_result() {
  local temp hash
  hash=$(digest "$work/actual") || return 1
  temp=$(mktemp "$cache/.pending.XXXXXXXX") || return 1
  { printf '%s %s\n' "$key" "$hash" && cat "$work/actual"; } > "$temp" &&
    mv -f "$temp" "$entry" || rm -f "$temp"
}
named_result() {
  sed -e "1s|^ok @test@|ok $row:$number $testname|" \
      -e "1s|^FAIL @test@|FAIL $row:$number $testname|" \
      -e "s|^@again@ |gaucho test --replay $row $number |" "$work/actual" || return 1
  grep -q '^ok @test@' "$work/actual" && ! grep -q '^FAIL ' "$work/actual"
}
test_group() {
  local row=$1 number testname failed=0 cache= compiler= selection=
  rm -f "$work/names" "$work/done"
  drive testList "$row" || return 1
  [[ -s $work/names ]] || return 1
  if [[ -n ${HOME:-} ]]; then
    cache="$HOME/Library/Caches/gaucho/verdicts-v1"
    (umask 077; mkdir -p "$cache") && compiler=$(digest "$kit/driver") || cache=
  fi
  while read -r number testname; do
    selection=" $number fresh"
    test_case "$row" || failed=1
  done < "$work/names"
  return "$failed"
}
test_case() {
  local row=$1 status=0 pid timer
  local args=()
  rm -rf "$work"/{case,written,program,done,actual}
  mkdir -p "$work/case/lent" "$work/written"
  local named=no entry= key= programHash=
  if [[ $row == "examples "* ]]; then
    local module
    module=${row#examples }
    [[ $module =~ ^[a-zA-Z0-9_/]+\.gh$ && $module != /* ]] || { echo "expected examples MODULE.gh"; return 1; }
    drive exampleSource "$module" || return 1
    rm "$work/done"
    printf '%s' "$module" >"$work/case/lent/file"
    module=${module%.gh}
    printf '%s' "${module//\//.}" >"$work/case/lent/module"
    "$kit/examples" "$work/case/lent" "$work/written" || return 1
    drive examples "$module" || return 1
    named=yes
  elif [[ $row == *.gh && $row != *" "* ]]; then
    [[ $row =~ ^[a-zA-Z0-9_./-]+$ && $row != /* ]] || { echo "expected a relative test path"; return 1; }
    named=yes
    if [[ -z $selection ]]; then test_group "$row"; return; fi
    drive named "$row$selection" || return 1
    if [[ $selection == *" fresh" ]]; then
      if [[ -n $cache ]] && programHash=$(digest "$work/program"); then
        key="$compiler-$programHash"
        entry="$cache/$key"
        if cached_result; then named_result; return; fi
      fi
    fi
  else
    drive test "$row" || return 1
    [[ $row != *" "*" "* ]] || args=(case/lent written)
  fi
  [[ -z ${GAUCHO_TEST_TRACE:-} ]] || echo "running ${testname:-$row}" >&2
  chmod 755 "$work/program"
  (cd "$work" && ulimit -f 31250 && exec env -i ./program ${args[@]+"${args[@]}"}) </dev/null >"$work/actual" 2>"$work/errors" &
  pid=$!
  (sleep 120 & alarm=$!; trap 'kill "$alarm" 2>/dev/null; exit' TERM; wait "$alarm"; kill -KILL "$pid" 2>/dev/null) &
  timer=$!
  wait "$pid" 2>/dev/null || status=$?
  kill "$timer" 2>/dev/null || :
  wait "$timer" 2>/dev/null || :
  if ((status > 128)); then echo "the program: it was stopped by signal $((status-128))"; return 1; fi
  if ((status)); then cat "$work/actual"; echo "the program ended with $status"; return 1; fi
  rm "$work/done"
  if [[ $selection == *" fresh" ]]; then
    if [[ -n $entry && -s $work/actual ]] && grep -Eq '^(ok @test@|FAIL )' "$work/actual"; then save_result || :; fi
    named_result
  elif [[ $named == yes ]]; then
    cat "$work/actual"
    [[ -s $work/actual ]] && ! grep -q '^FAIL ' "$work/actual"
  else
    # A saved transcript may itself contain a failed law, even across lines.
    local source="./${row%% *}"
    if { grep -Eq '^[[:space:]]*import[[:space:]]+std[.]tries([ (]|$)' "$source" &&
         grep -q ': BROKEN by ' "$work/actual" && grep -Eq ', made from [0-9]+$' "$work/actual"; } ||
       { grep -Eq '^[[:space:]]*import[[:space:]]+std[.]expect([ (]|$)' "$source" &&
         grep -Eq '^FAIL .*\.gh:[0-9]+:' "$work/actual"; }; then
      cat "$work/actual"
      return 1
    fi
    drive compare "$row"
  fi
}
if [[ $verb == test ]]; then
  if [[ $file == *.gh ]]; then test_case "$file"; exit; fi
  exact=0 total=0
  while IFS= read -r row || [[ -n $row ]]; do
    total=$((total+1))
    if reason=$(test_case "$row"); then
      [[ -z $reason ]] || printf '%s\n' "$reason"
      echo "exact ${row%% *}"; exact=$((exact+1))
    else echo "failed ${row%% *}: $reason"; fi
  done < "$file"
  echo "$exact/$total exact"
  ((total && exact == total))
  exit
fi
[[ $verb == run ]] && asked=build || asked=$verb
if ! drive "$asked" "$name" > "$work/said"; then placed < "$work/said" >&2; exit 1; fi
if [[ $asked == build ]]; then chmod 755 "$work/program"; fi
cat "$work/said"
if [[ $verb == run ]]; then
  env -i "$work/program" ${files[@]+"${files[@]}"} ${lent[@]+"${lent[@]}"}
fi
