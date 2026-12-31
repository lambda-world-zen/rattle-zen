#!/bin/bash
# bash check.sh PACKAGES: a pinned dual-version Gaucho project through the compiler's packages module
# (lang/fork/gaucho/src/packages, test driver built by its check.sh). One library repository with two
# commits; the project pins both as old and new. Lock reproducible, offline rebuild byte-identical
# despite local edits, both versions checked side by side, a value of one where the other is asked
# refused naming both hashes, a tampered dependency object refused before use, build scripts refused.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
pk=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
root=$(cd "$here/../../../.." && pwd)
prelude=$root/lang/std/typeclass/prelude.rz
[[ -f $prelude ]] || prelude=$root/lang/std/typeclass/prelude.gh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
export TMPDIR=$work
g() { git -C "$1" -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false "${@:2}"; }
n=0
pass() { n=$((n + 1)); echo "ok $n $*"; }
git init -q bank
echo 'data Account = Account Nat' > bank/account.gh
g bank add -A && g bank commit -qm v1
c1=$(g bank rev-parse HEAD); t1=$(g bank rev-parse 'HEAD^{tree}')
echo 'data Account = Account Nat Text' > bank/account.gh
g bank add -A && g bank commit -qm v2
c2=$(g bank rev-parse HEAD); t2=$(g bank rev-parse 'HEAD^{tree}')
mkdir app
cat > app/gaucho.toml <<TOML
[package]
name = "app"
version = "1.0.0"

[dependencies]
old = { git = "../bank", commit = "$c1", tree = "$t1" }
new = { git = "../bank", commit = "$c2", tree = "$t2" }
TOML
cp "$here/side.gh" "$here/mixed.gh" app/
"$pk" manifest lock app/gaucho.toml > app/gaucho.lock
(cd app && "$pk" manifest lock gaucho.toml) | cmp - app/gaucho.lock
pass "lock: $(grep -c '^source' app/gaucho.lock) sources, same bytes from another folder"
"$pk" rebuild app/gaucho.toml app/gaucho.lock one
echo 'data Account = Broken' > bank/account.gh; echo 'data Extra = Extra' > bank/extra.gh
"$pk" rebuild app/gaucho.toml app/gaucho.lock two
diff -r one two
g bank checkout -q -- account.gh; rm bank/extra.gh
pass "offline rebuild twice, byte-identical, local edits ignored: $(ls one/objects | wc -l | tr -d ' ') objects"
"$pk" check app/gaucho.toml app/gaucho.lock "$prelude" app/side.gh > out
grep -qx checked out
pass "both versions side by side checked: $(grep -c ':' out) signatures"
if "$pk" check app/gaucho.toml app/gaucho.lock "$prelude" app/mixed.gh > out 2> err; then echo "mixed accepted" >&2; exit 1; fi
h1=$(cut -f3 one/names.tsv | sed -n 2p); h2=$(cut -f3 one/names.tsv | sed -n 1p)
grep -q "$h1" err && grep -q "$h2" err || { echo "refusal does not name both versions: $(cat err)" >&2; exit 1; }
pass "v2 where v1 is asked refused: $(cat err)"
# tampered dependency: every object loose, then v1's blob replaced by v2's
git clone -q --no-local bank tamper-bank; rm -f tamper-bank/.git/objects/pack/pack-*
for o in $(g bank rev-list --objects --all | cut -d' ' -f1); do t=$(g bank cat-file -t "$o"); g bank cat-file "$t" "$o" | g tamper-bank hash-object -t "$t" -w --stdin --literally >/dev/null; done
b1=$(g bank rev-parse "$c1:account.gh"); b2=$(g bank rev-parse "$c2:account.gh")
f1=tamper-bank/.git/objects/${b1:0:2}/${b1:2}; f2=tamper-bank/.git/objects/${b2:0:2}/${b2:2}
chmod u+w "$f1"; cp "$f2" "$f1"
mkdir tamper; sed 's#\.\./bank#../tamper-bank#' app/gaucho.toml > tamper/gaucho.toml
sed 's# \.\./bank$# ../tamper-bank#' app/gaucho.lock > tamper/gaucho.lock; cp app/side.gh tamper/
for cmd in "rebuild tamper/gaucho.toml tamper/gaucho.lock bad" "check tamper/gaucho.toml tamper/gaucho.lock $prelude tamper/side.gh"; do
  if "$pk" $cmd > out 2> err; then echo "tampered accepted: $cmd" >&2; exit 1; fi
  grep -q "corrupt object $b1" err; test ! -e bad
done
pass "tampered dependency refused before use: $(cat err)"
printf '[package]\nname = "app"\nversion = "1.0.0"\nbuild = "make"\n' > app/scripted.toml
if "$pk" manifest lock app/scripted.toml > out 2> err; then exit 1; fi
grep -q "would run code" err; pass "build script refused: $(cat err)"
echo "dual-version project: $n checks passed"
