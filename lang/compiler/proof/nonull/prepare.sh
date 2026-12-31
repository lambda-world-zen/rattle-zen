#!/bin/bash
# Run in the Mac archive. Only the last line commits this stream.
# Linux re-exports every core before accepting the corresponding module.
set -euo pipefail
export LC_ALL=C
rev=${1:?commit}
[[ $rev =~ ^[0-9a-f]{40}$ ]]
here=$(cd "$(dirname "$0")" && pwd -P)
cd "$here/../../../.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp"/{stage/editor,stage/syntax,in}
cp gaucho/editor/json.gh "$tmp/stage/editor/"
cp gaucho/compiler/syntax/chars.gh "$tmp/stage/syntax/"
cp "$here"/*.gh "$tmp/stage/"
bash seed/build.sh /Volumes/TB4/zen-seed/candidate-838259b "$tmp/stage/translate.gh" "$tmp/translate" >&2
bash "$here/export.sh" "$tmp/export" >&2

emit() {
  local name=$1 expected=$2 result hash payload
  mkdir "$tmp/$name"
  result=$("$tmp/translate" "$tmp/in" "$tmp/$name")
  [[ $result == "$expected" ]] || { echo "$name: unexpected translation: $result" >&2; exit 1; }
  hash=$(shasum -a 256 "$tmp/in/core.json" | cut -d' ' -f1)
  if [[ $expected == translated ]]; then
    [[ -s $tmp/$name/scope ]]
    if [[ $name != missing-field ]]; then cat "$tmp/$name/scope" >>"$tmp/seen"; fi
    [[ -s $tmp/$name/Program.antt ]]
    payload=$(base64 <"$tmp/$name/Program.antt" | tr -d '\r\n')
  else
    [[ ! -e $tmp/$name/Program.antt ]]
    payload=$(printf '%s' "$result" | base64 | tr -d '\r\n')
  fi
  printf '%s\t%s\t%s\n' "$name" "$hash" "$payload"
}

printf 'nonull-v2\t%s\n' "$rev"
std=lang/std/typeclass
for file in lang/examples/hello.rz "$std"/examples/*.rz lang/compiler/core/examples/*.rz "$here"/programs/*.rz; do
  "$tmp/export" "$std/prelude.rz" "$std/concurrent.rz" "$file" >"$tmp/in/core.json"
  name=${file##*/}
  emit "${name%.rz}" translated
done
for name in missing-field null-literal null-operation; do
  cp "$here/programs/refused/$name.json" "$tmp/in/core.json"
  case $name in
    missing-field) emit "$name" translated ;;
    null-literal) emit "$name" "definition 0: None is not a value of the model" ;;
    null-operation) emit "$name" "definition 0: the operation nullPointer is not in the model" ;;
  esac
done
sort -u "$tmp/seen" | while read -r kind name; do printf "seen\t%s\t%s\n" "$kind" "$name"; done
echo complete
