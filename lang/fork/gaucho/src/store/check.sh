#!/bin/bash
# Runs the standalone tools' own checks (tools/gaucho-git, gaucho-imports, gaucho-invalidate, gaucho-data-id, gaucho-type-index, and gaucho-versions' calls.sh) against the
# compiler's store module in their place: same commands, same outputs, same refusals. Needs rustc and git.
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
root=$(cd ../../../../.. && pwd)
src=..
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/crate/identity" "$work/crate/store/index"
cp "$src/syntax.rs" "$src/capture.rs" "$src/matrix.rs" "$src/bindings.rs" "$src/linked.rs" "$work/crate/"
if grep -q 'fn scheme_view' "$src/check.rs"; then cp "$src/check.rs" "$work/crate/"; else cat "$src/check.rs" "$root/tools/gaucho-identity/view.rs" > "$work/crate/check.rs"; fi
cp ../identity/mod.rs ../identity/encode.rs ../identity/sha256.rs ../identity/store.rs "$work/crate/identity/"
cp mod.rs data.rs git.rs lock.rs invalidate.rs index.rs "$work/crate/store/"
cp index/search.rs "$work/crate/store/index/"
cp ../resolve.rs "$work/crate/"
cp cli.rs "$work/crate/main.rs"
rustc --edition 2021 -O -D warnings "$work/crate/main.rs" -o "$work/store"

fail=0
# tool:binary:subcommand[:script:source]
for pair in git:gaucho-git:git imports:imports: invalidate:invalidate:invalidate data-id:data-id:data versions:calls:calls:calls.sh:calls.rs type-index:index:index; do
  IFS=: read -r tool bin sub script source <<<"$pair"; script=${script:-check.sh}; source=${source:-main.rs}
  dir=$root/tools/gaucho-$tool
  python3 -I - "$dir/$script" "$work/$tool.sh" "$dir" "$work/store" "$bin" "$sub" "$source" <<'PY'
import re, sys
src, dst, d, store, b, sub, source = sys.argv[1:]
s = open(src).read()
s = s.replace('cd "$(dirname "$0")"', f'cd "{d}"', 1)
pat = re.compile(r'^rustc [^\n]*?\b' + re.escape(source) + r' -o "\$work/' + re.escape(b) + r'"$', re.M)
wrap = f'printf \'#!/bin/sh\\nexec "%s" {sub} "$@"\\n\' "{store}" > "$work/{b}"; chmod +x "$work/{b}"'
s, n = pat.subn(lambda m: wrap, s)
assert n == 1, (src, n)
open(dst, 'w').write(s)
PY
  if out=$(bash "$work/$tool.sh" 2>&1); then echo "$tool: $(echo "$out" | tail -1)"; else echo "FAIL $tool:"; echo "$out" | tail -5; fail=1; fi
done
[ $fail = 0 ] && echo "all as expected" || { echo "differences found"; exit 1; }
