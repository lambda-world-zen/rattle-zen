#!/bin/bash
# check-incremental.sh RATTLE LIBRARY POLICY_RT
# One `--incremental` compiler process builds the folder-permission program, then rebuilds it after three
# one-line edits. Every result must be a Mac arm64 program that runs and prints the edited answer.
# Works with the bash 3.2 that macOS ships.
set -eo pipefail
rattle=$1; lib=$2; src=$3; t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
[ "$(uname -sm)" = "Darwin arm64" ] || { echo "needs an Apple silicon Mac"; exit 1; }
libs=(); below=
for c in core os access global alloc heap std; do libs+=("$c=$lib/$c/src/lib.rt$below"); below="$below,$c"; done
set_start() { sed "s/let mut total = [0-9]*usize/let mut total = ${1}usize/" "$src" > "$t/main.rt.new"; mv "$t/main.rt.new" "$t/main.rt"; }
set_start 0; mkfifo "$t/in"
"$rattle" build --unproved --incremental --target aarch64-macos --crate-name main --output "$t/app" \
  --library-crates core,os,access,global,alloc,heap,std "${libs[@]}" "main=$t/main.rt,core,std" < "$t/in" > "$t/log" 2>&1 &
pid=$!; exec 3> "$t/in"
now() { python3 -c 'import time; print(int(time.time()*1000))'; }
built() { local i=0; while [ "$(grep -cE '^(ok|failed)$' "$t/log" || true)" -lt "$1" ]; do i=$((i+1)); [ $i -lt 1200 ] || { cat "$t/log"; return 1; }; sleep 0.05; done
  tail -1 "$t/log" | grep -qx ok || { cat "$t/log"; return 1; }; }
round=0
for start in 0 1 2 3; do
  [ $round -eq 0 ] || set_start $start
  round=$((round+1)); s=$(now); echo >&3; built $round; ms=$(( $(now) - s ))
  kind=$(file -b "$t/app")
  case $kind in *Mach-O*arm64*) ;; *) echo "FAIL: build $round made $kind"; exit 1;; esac
  said=$("$t/app" grant 2 /srv/team/a /tmp | tr '\n' ' ')
  want="true false $((9 + start)) "
  [ "$said" = "$want" ] || { echo "FAIL: build $round printed '$said', expected '$want'"; exit 1; }
  echo "build $round (total starts at $start): ${ms} ms, Mac arm64 program, prints: $said"
done
exec 3>&-; wait $pid || true
echo pass
