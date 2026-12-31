#!/bin/bash
# Runs the standalone tools' own checks (tools/gaucho-manifest, tools/gaucho-rebuild) against the
# compiler's packages module in their place, same commands, outputs and refusals, then the pinned
# dual-version project of lang/fork/examples/packages. Needs rustc and git.
set -euo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"
root=$(cd ../../../../.. && pwd)
src=..
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
c=$work/crate
mkdir -p "$c/identity" "$c/store/index" "$c/packages"
cp "$src/syntax.rs" "$src/capture.rs" "$src/matrix.rs" "$src/bindings.rs" "$src/linked.rs" "$src/check.rs" "$src/resolve.rs" "$c/"
cp ../identity/mod.rs ../identity/encode.rs ../identity/sha256.rs ../identity/store.rs "$c/identity/"
cp ../store/mod.rs ../store/data.rs ../store/git.rs ../store/lock.rs ../store/invalidate.rs ../store/index.rs "$c/store/"
cp ../store/index/search.rs "$c/store/index/"
cp mod.rs command.rs manifest.rs rebuild.rs "$c/packages/"
cp ../store/cli.rs "$c/store_main.rs"
cp cli.rs "$c/main.rs"
rustc --edition 2021 -O -D warnings "$c/main.rs" -o "$work/packages"
rustc --edition 2021 -O -D warnings "$c/store_main.rs" -o "$work/store"

fail=0
for tool in manifest rebuild; do
  dir=$root/tools/gaucho-$tool
  python3 -I - "$dir/check.sh" "$work/$tool.sh" "$dir" "$work" <<'PY'
import re, sys
src, dst, d, w = sys.argv[1:]
s = open(src).read()
s = s.replace('cd "$(dirname "$0")"', f'cd "{d}"', 1)
def wrap(b, cmd, binary='packages'):
    return f'printf \'#!/bin/sh\\nexec "%s" {cmd} "$@"\\n\' "{w}/{binary}" > "$work/{b}"; chmod +x "$work/{b}"'
subs = [
    (r'^rustc [^\n]*\.\./gaucho-git/main\.rs -o "\$work/gaucho-git"$', wrap('gaucho-git', 'git', 'store')),
    (r'^rustc [^\n]*main\.rs -o "\$work/gaucho-manifest"$', wrap('gaucho-manifest', 'manifest')),
    (r'^for name in git manifest data-id; do\n[^\n]*\ndone$',
     '\n'.join([wrap('gaucho-git', 'git', 'store'), wrap('gaucho-manifest', 'manifest'), wrap('gaucho-data-id', 'data', 'store')])),
    (r'^rustc [^\n]*main\.rs -o "\$work/rebuild"$', wrap('rebuild', 'rebuild')),
]
total = 0
for pat, rep in subs:
    s, k = re.subn(pat, lambda m: rep, s, flags=re.M)
    total += k
assert total == 2, (src, total)
open(dst, 'w').write(s)
PY
  if out=$(bash "$work/$tool.sh" 2>&1); then echo "$tool: $(echo "$out" | tail -1)"; else echo "FAIL $tool:"; echo "$out" | tail -5; fail=1; fi
done
if out=$(bash "$root/lang/fork/examples/packages/check.sh" "$work/packages" 2>&1); then echo "$out"; else echo "FAIL dual-version project:"; echo "$out" | tail -5; fail=1; fi
# gaucho package, as the kit's launcher calls it: the library file and a private work folder first.
mkdir "$work/private" "$work/library"
cp "$root"/lang/std/{typeclass/prelude.rz,typeclass/concurrent.rz,host/host.gh,integers/integers.gh,text/text.gh} "$work/library/"
prelude=$work/library/prelude.rz
printf '#!/bin/sh\nshift\nexec "%s" package "%s" "%s" "$@"\n' "$work/packages" "$prelude" "$work/private" >"$work/gaucho"
chmod +x "$work/gaucho"
if out=$(bash "$root/lang/fork/examples/packages/command.sh" "$work/gaucho" 2>&1); then echo "$out"; else echo "FAIL gaucho package:"; echo "$out" | tail -5; fail=1; fi
[ $fail = 0 ] && echo "all as expected" || { echo "differences found"; exit 1; }
