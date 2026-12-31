#!/bin/bash
# Lays a folder from which a peer receives calls and answers them: bash gaucho/remote/receiver.sh STAGE_ONE LIBRARY FOLDER
# STAGE_ONE and LIBRARY as in build.sh; FOLDER must not exist. It gets the peer, its outer layer launch.sh (the one piece
# that starts programs, and only builder.sh), the compiler with its driver and library, the checker verify.gh and builder.sh. Start it with
#   FOLDER/launch FOLDER/builder FOLDER FOLDER/peer --input --listen PORT     (absolute paths; keys on standard input)
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); gaucho=$(cd "$here/.." && pwd)
one=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); library=$(cd "$2" && pwd); mkdir "$3"; to=$(cd "$3" && pwd)

# Bootstrap on the packaging Mac. No standalone compiler, C launcher or
# toolchain paths travel with the receiver.
mkdir "$to/kept" "$to/verifying" "$to/kit"
bash "$gaucho/tools/install.sh" "$one" "$to/bootstrap"
mv "$to/bootstrap"/{driver,gaucho,pieces} "$to/kit/"
rm -rf "$to/bootstrap"
cp -R "$library" "$to/kit/library"
cp "$here/builder.sh" "$to/builder"; cp "$here/launch.sh" "$to/launch"; chmod 755 "$to/builder" "$to/launch"

in=$to/verifying
cp -R "$gaucho/remote" "$gaucho/std" "$gaucho/store" "$gaucho/compiler/syntax" "$gaucho/compiler/types" "$gaucho/compiler/core" "$in/"
for name in verify peer; do
  cp "$here/$name.gh" "$in/"
  "$to/kit/gaucho" build "$in/$name.gh" -o "$to/$name"
done
rm -rf "$in"
# Invalidate kept builds when any compiler, library, object or build rule changes.
(cd "$to" && find kit verify builder -type f | LC_ALL=C sort | xargs shasum -a 256 | shasum -a 256 | cut -c1-64) > "$to/version"
