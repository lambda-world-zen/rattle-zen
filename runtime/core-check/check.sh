#!/usr/bin/env bash
# Builds core.rt with its check on an Apple silicon Mac and compares the output with expected.txt.
#   check.sh [KIT]    KIT is an installed Rattle Mac kit
set -euo pipefail
[[ $(uname -sm) == "Darwin arm64" ]] || { echo 'needs an Apple silicon Mac' >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
kit=${1:-${GAUCHO_HOME:-$HOME/Library/Caches/rattle-zen/mac-v2}}
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho-core.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT
! grep -n '\bunsafe\b' "$here/../core.rt" | grep -v '//' || { echo 'unsafe in core.rt'; exit 1; }
{ echo '#![dialect(Rust)]'; cat "$here/../core.rt" "$here/check.rt"; } > "$work/main.rt"
"$kit/rattle-mac" --app "$work/main.rt" -o "$work/check" -O3 > "$work/said" 2>&1 || { sed '/^Traceback/,$d' "$work/said" | head -60; exit 1; }
"$work/check" > "$work/got"
diff "$here/expected.txt" "$work/got" && echo "core: all as expected"
