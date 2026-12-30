#!/bin/bash
# Builds one generated .rt file with the official x86 Rattle kit (unproved), for checks on the Linux server.
#   lang/compiler/hkt/build-x86.sh SOURCE.rt OUTPUT [KIT]
set -euo pipefail
src=$(realpath "$1") out=$(realpath -m "$2") kit=${3:-${RATTLE_X86_KIT:?set RATTLE_X86_KIT to the official x86-64 Linux Rattle kit}}
work=$(mktemp -d -t rz-build.XXXXXX); trap 'rm -rf "$work"' EXIT
cd "$kit"; libs=() deps=""
for crate in core os access global alloc heap std; do libs+=("$crate=library/$crate/src/lib.rt$deps"); deps="$deps,$crate"; done
TMPDIR="$work" ./rattle build --unproved -O3 --crate-name app --output "$out" \
  --library-crates core,os,access,global,alloc,heap,std "${libs[@]}" "app=$src,core,std" >&2
