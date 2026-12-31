#!/bin/bash
# Lays a folder from which a peer receives calls and answers them: bash gaucho/remote/receiver.sh STAGE_ONE LIBRARY FOLDER
# STAGE_ONE and LIBRARY as in build.sh; FOLDER must not exist. It gets the peer, the launcher (C, the one piece that can
# start a program), the compiler with its driver and library, the checker verify.gh and builder.sh. Start it with
#   FOLDER/launch FOLDER/builder FOLDER FOLDER/peer --input --listen PORT     (absolute paths; keys on standard input)
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); gaucho=$(cd "$here/.." && pwd); lang=$(cd "$gaucho/../lang" && pwd)
one=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); library=$(cd "$2" && pwd); mkdir "$3"; to=$(cd "$3" && pwd)
mkdir -p "$to/kept" "$to/gaucho/compiler" "$to/verifying"
cp "$one" "$to/compiler"; cp -R "$library" "$to/library"; cp -R "$gaucho/compiler/macho" "$to/gaucho/compiler/macho"; cp -R "$gaucho/runtime" "$to/gaucho/runtime"
cp "$here/builder.sh" "$to/builder"; chmod 755 "$to/builder"
cc -O2 -Wall -Werror -o "$to/launch" "$lang/runtime/host/launch.c"
in=$to/verifying; cp -R "$gaucho/remote" "$gaucho/std" "$gaucho/store" "$gaucho/compiler/syntax" "$gaucho/compiler/types" "$gaucho/compiler/core" "$in/"
cp "$here/verify.gh" "$in/verify.gh"; cp -R "$library" "$in/library"; echo 'object verify.gh' > "$in/job"
bash "$gaucho/compiler/macho/build.sh" "$to/compiler" "$in" "$to/verify" > "$to/verify.log" 2>&1 || { tail -c 3000 "$to/verify.log" >&2; exit 1; }
rm -rf "$in" "$to/verify.log"
bash "$here/build.sh" "$to/compiler" "$library" "$to/peer"
# What decides a build: a change in any of these starts a new shelf of kept builds.
(cd "$to" && find compiler library gaucho verify builder -type f | sort | xargs shasum -a 256 | shasum -a 256 | cut -c1-64) > "$to/version"
