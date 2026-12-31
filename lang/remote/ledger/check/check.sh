#!/bin/bash
# The Remote receiver ledger: retries, both winners of each race, timer
# order across calls, receipt eviction, threads, and nine wrong ledgers that
# must each be noticed. Needs rustc and python3.
set -eu
export PATH="$HOME/.cargo/bin:$PATH"
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
rustc --edition=2021 -O --crate-type=lib --crate-name protocol "$here/../../protocol/src/lib.rs" -o libprotocol.rlib
build() { # NAME SOURCE LINTS
  mkdir "$1"
  rustc --edition=2021 -O --cap-lints="$3" --crate-type=lib --crate-name ledger "$2" --extern protocol=libprotocol.rlib -o "$1/libledger.rlib" &&
  rustc --edition=2021 -O --cap-lints="$3" "$here/check.rs" -L "$work" --extern protocol=libprotocol.rlib --extern ledger="$1/libledger.rlib" -o "$1/check"
}
build right "$here/../src/lib.rs" warn
./right/check
python3 -I - "$here/../src/lib.rs" <<'PY'
import sys
source = open(sys.argv[1]).read()
wrong = {
    'second-fetch': ('_ => Action::Attached,', '_ => Action::Fetch,'),
    'changed-accepted': ('if hash != original {', 'if false && hash != original {'),
    'cancel-after-result': ('Phase::Done(_) => return Action::Idle,', 'Phase::Done(_) => {}'),
    'late-event-wins': ('if now >= due || matches!(event, Event::Cancel) {', 'if matches!(event, Event::Cancel) {'),
    'cancelled-before-cleanup': ('} else if matches!(event, Event::Cleaned) {', '} else if matches!(event, Event::Cleaned | Event::Finished(_)) {'),
    'cleanup-from-late-event': ('e.until = now.min(due).saturating_add(self.cleanup_ms);', 'e.until = now.saturating_add(self.cleanup_ms);'),
    'lease-ignored': ('self.until.min(self.lease.unwrap_or(u64::MAX))', 'self.until'),
    'reconnect-keeps-lease': ('Event::Reconnected => {\n                e.lease = None;', 'Event::Reconnected => {'),
    'receipts-kept': ('|| now < e.until);', '|| true);'),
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
[ "$(cat *.said | grep -c ': noticed at check.rs')" = 9 ]
echo "nine wrong ledgers noticed"
