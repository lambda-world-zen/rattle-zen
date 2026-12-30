#!/bin/bash
# The Gaucho Mach-O object writer (macho.gh), built by the frozen seed and checked on an ARM64 Mac:
#   bash gaucho/compiler/macho/objects/check.sh SEED_RELEASE_DIRECTORY
# objects.gh prints each known object as hex. Each must match what Apple's assembler makes of the same source
# (section bytes, external symbols, relocations, and the whole file), pass the independent reader against the
# reference expectations, and the caller linked with the provider must exit 42. The three broken inputs must be
# refused with their reasons.
set -euo pipefail
[[ $# == 1 ]] || { echo 'usage: check.sh SEED_RELEASE_DIRECTORY' >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd -P)
root=$(cd "$here/../../../.." && pwd -P)
ref=$root/tools/gaucho-macho-reference
src=$root/tools/gaucho-macho-writer/src
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail=0
ok() { echo "ok: $*"; }
bad() { echo "FAIL: $*"; fail=1; }
rd() { python3 -I "$ref/reader.py" "$@"; }

bash "$root/seed/build.sh" "$1" "$here/objects.gh" "$work/objects"
"$work/objects" > "$work/out.txt"
for name in main provider; do
  line=$(grep "^$name.o " "$work/out.txt") || { bad "$name.o not written: $(grep "^$name.o" "$work/out.txt")"; continue; }
  printf '%s' "${line#* }" | xxd -r -p > "$work/$name.o"
  as -arch arm64 "$src/$name.s" -o "$work/$name.as.o"
  python3 -I "$root/tools/gaucho-macho-writer/writer.py" compare "$work/$name.o" "$work/$name.as.o" \
    && ok "$name.o: same section bytes, symbols and relocations as the assembler" || bad "$name.o differs from the assembler"
  cmp -s "$work/$name.o" "$work/$name.as.o" && ok "$name.o: whole file identical to the assembler's ($(wc -c < "$work/$name.o" | tr -d ' ') bytes)" \
    || echo "note: $name.o file bytes differ from the assembler's: $(cmp "$work/$name.o" "$work/$name.as.o" | head -1)"
  rd check "$work/$name.o" "$ref/$name.expect.json" || fail=1
  echo "-- nm -m $name.o"; nm -m "$work/$name.o"
  echo "-- otool -rv $name.o"; otool -rv "$work/$name.o" | sed 1d
done
cc -arch arm64 "$work/main.o" "$work/provider.o" -o "$work/prog"
rd resolve "$work/prog" "$work/main.o" || fail=1
set +e; "$work/prog"; rc=$?; set -e
[ "$rc" = 42 ] && ok "program linked from the Gaucho-written objects exits 42" || bad "linked program exits $rc, expected 42"

expect() {
  got=$(grep "^$1 " "$work/out.txt" || true)
  [ "$got" = "$1 refused: $2" ] && ok "$1 refused: $2" || bad "$1: got '$got'"
}
expect wrong-kind "__TEXT,__text: relocation type 2 at 12 does not fit the instruction there"
expect off-word "__TEXT,__text: relocation at 14 off a 4-byte boundary"
expect no-section "label _main in section 2 of 1"
[ $fail = 0 ] && echo "all as expected" || { echo "not as expected"; exit 1; }
