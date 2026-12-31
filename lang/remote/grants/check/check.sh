#!/bin/bash
# The Remote grant table: its rules, the proved model's answers, threads, and
# seven wrong tables that must be noticed. Needs rustc and python3.
set -eu
export PATH="$HOME/.cargo/bin:$PATH"
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
rustc --edition=2021 -O --crate-type=lib --crate-name protocol "$here/../../protocol/src/lib.rs" -o libprotocol.rlib
build() { # NAME SOURCE
  mkdir "$1"
  rustc --edition=2021 -O --cap-lints="$3" --crate-type=lib --crate-name grants "$2" --extern protocol=libprotocol.rlib -o "$1/libgrants.rlib" &&
  rustc --edition=2021 -O --cap-lints="$3" "$here/check.rs" -L "$work" --extern protocol=libprotocol.rlib --extern grants="$1/libgrants.rlib" -o "$1/check"
}
build right "$here/../src/lib.rs" warn
./right/check
python3 -I - "$here/../src/lib.rs" <<'PY'
import sys
source = open(sys.argv[1]).read()
wrong = {
    'any-call': ('.filter(|h| h.key == key)', ''),
    'caller-size': ('a.max_bytes.min(rule.max_bytes)', 'a.max_bytes'),
    'caller-time': ('a.until.min(self.now.saturating_add(rule.ms))', 'a.until'),
    'never-counts': ('h.left -= len as u64;', ''),
    'revoke-keeps-handles': ('self.live.retain(|_, h| (h.key.0, h.object) != (peer, object));', ''),
    'close-keeps-handles': ('self.live.retain(|_, h| h.key != key);', ''),
    # Checks the limit, lets go of the lock, then writes back what it saw.
    'counts-late': ('h.left -= len as u64;', '''let left = h.left - len as u64;
        drop(s);
        std::thread::yield_now();
        if let Some(h) = self.lock().live.get_mut(&handle) { h.left = left; }'''),
}
for name, (old, new) in wrong.items():
    assert source.count(old) == 1, name
    open(name + '.rs', 'w').write(source.replace(old, new))
PY
for f in *.rs; do
  n=${f%.rs}
  ( build "$n" "$f" allow || { echo "$n: does not build"; exit; }
    if ./"$n"/check >"$n.log" 2>&1; then echo "$n: NOT NOTICED"
    else echo "$n: noticed at $(grep -o 'check.rs:[0-9]*' "$n.log" | head -1)"; fi ) >"$n.said" 2>&1 &
done
wait
cat *.said
[ "$(grep -c ': noticed at check.rs' <(cat *.said))" = 7 ]
echo "seven wrong tables noticed"
