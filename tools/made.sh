#!/bin/bash
# made.sh FOLDER [RELEASE_DIRECTORY]: makes the gaucho command of this checkout in FOLDER/made, by the frozen compiler and
# the compiler written in Gaucho, with no Rust, and prints its path. For a check that was given no command:
#   driver=${1:-$(bash gaucho/tools/made.sh "$work")}
# It takes about half a minute on a quiet Mac, so several checks in a row should be given one command.
set -euo pipefail; export LC_ALL=C
[[ $# -ge 1 && $(uname -sm) == 'Darwin arm64' ]] || { echo 'usage on Apple silicon: made.sh FOLDER [RELEASE_DIRECTORY]' >&2; exit 64; }
tools=$(cd "$(dirname "$0")" && pwd -P); root=$(cd "$tools/../.." && pwd -P); at=$(cd "$1" && pwd -P)
release=${2:-/Volumes/TB4/zen-seed/candidate-838259b}; [[ -d $release ]] || { echo "no frozen compiler at $release" >&2; exit 76; }
{ bash "$root/seed/build.sh" "$release" "$root/gaucho/compiler/main.gh" "$at/made.one" && bash "$tools/install.sh" "$at/made.one" "$at/made"; } > "$at/made.log" 2>&1 ||
  { tail -c 2000 "$at/made.log" >&2; exit 1; }
echo "$at/made/gaucho"
