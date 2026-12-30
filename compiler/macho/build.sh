#!/bin/bash
# Stage-one host bridge. SOURCE is a folder with library/ and job ("object PATH").
set -euo pipefail
export LC_ALL=C
[[ $# == 3 && $(uname -sm) == 'Darwin arm64' ]] || {
  echo 'usage on Apple silicon: build.sh STAGE_ONE SOURCE NEW_EXECUTABLE' >&2; exit 2
}
dest=$3
case "$dest" in
  *.[aA][pP][pP]|*/) echo "choose a file name outside the .app bundle convention" >&2; exit 1 ;;
esac
[[ $dest == /* ]] || dest=$PWD/$dest
[[ ! -e $dest && ! -L $dest ]] || { echo "output already exists" >&2; exit 1; }
work=$(mktemp -d "$(dirname "$dest")/.gaucho.XXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir "$work/out"
env -i "$1" "$2" "$work/out"
[[ $(cat "$work/out/verdict") == ok ]]
hex=$work/out/object.hex
[[ -s $hex ]] && [[ -f $hex ]] || { echo "compiler did not emit an object" >&2; exit 1; }
if grep -q '[^0-9a-f]' "$hex"; then echo "invalid object encoding" >&2; exit 1; fi
xxd -r -p "$hex" > "$work/program.o"
[[ $(stat -f %z "$hex") == $((2 * $(stat -f %z "$work/program.o"))) ]]
sdk=$(xcrun --sdk macosx --show-sdk-path)
version=$(xcrun --sdk macosx --show-sdk-version)
bin=$work/program
xcrun ld -arch arm64 -platform_version macos 13.0 "$version" -syslibroot "$sdk" \
  -no_adhoc_codesign "$work/program.o" -lSystem -o "$bin"
codesign --sign - --timestamp=none "$bin"
codesign --verify --strict "$bin"
codesign -dv "$bin" 2>&1 | grep -x 'Signature=adhoc' >/dev/null
[[ $(lipo -archs "$bin") == arm64 ]]
[[ $(otool -L "$bin" | awk 'NR>1 {print $1}') == /usr/lib/libSystem.B.dylib ]]
nm -uj "$bin" | awk '!/^_(abort|malloc|memcmp|memcpy|write)$/ {print "unexpected import", $0; bad=1} END {exit bad}'
nm -Uj "$bin" | awk '
  /^(__mh_execute_header|_main|_gh_apply|_gh[0-9]+(_apply[0-9]+)?|_gtext_(of_[0-9a-fA-F]*|join|same|say|say_nat|show))$/ {next}
  {print "unexpected definition", $0; bad=1} END {exit bad}'
ln "$bin" "$dest"
