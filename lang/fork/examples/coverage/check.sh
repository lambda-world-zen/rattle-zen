#!/bin/bash
# Run from the repository root with Rust and Python available.
set -eu
export PATH="$HOME/.cargo/bin:$PATH"
work=$(mktemp -d "${ZEN_SCRATCH:-$PWD}/coverage.XXXXXX")
trap 'rm -rf "$work"' EXIT
rustc --edition 2021 -Dwarnings lang/fork/gaucho/tools/check_dump.rs -o "$work/dump"
files=$(find lang -name '*.rz' | grep -v '^lang/std/typeclass/\(prelude\|concurrent\)\.rz$' | sort)
"$work/dump" . $files > "$work/actual"
python3 -I lang/fork/gaucho/tools/check_oracle.py $files > "$work/expected"
diff -u "$work/expected" "$work/actual"
grep -c '^==' "$work/actual"
rustc --edition 2021 -Dwarnings lang/fork/examples/coverage/main.rs -o "$work/flat"
python3 -I tools/gaucho-coverage/check.py "$work/flat"
"$work/flat" run tools/gaucho-match/order.rz > "$work/order"
diff -u tools/gaucho-match/order.out "$work/order"
cat "$work/order"
# Both alternatives fit. A false guard runs once, and the next arm sees the outer n.
"$work/flat" run lang/fork/examples/coverage/guard.gh > "$work/guard"
printf '2\n42\n' | diff -u - "$work/guard"
bash lang/fork/examples/matrix/check.sh
