#!/bin/bash
# The laws of fold.gh and list.gh on values, by the gaucho command: bash gaucho/std/check/list.sh GAUCHO
# GAUCHO is a kit's gaucho or lang/gaucho.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd -P); work=$(mktemp -d "${TMPDIR:-/tmp}/lists.XXXXXX"); trap 'rm -rf "$work"' EXIT
mkdir "$work/std"; cp "$here"/../{fold,list}.gh "$work/std/"; cp "$here/list.gh" "$work/laws.gh"; "$1" run "$work/laws.gh" > "$work/out" || { cat "$work/out"; exit 1; }
held=$(grep -c ': holds$' "$work/out" || true); all=$(grep -c . "$work/out" || true); grep -v ': holds$' "$work/out" | grep . || true
echo "$held of $all laws hold"; [[ $held == "$all" && $held == 24 ]]
