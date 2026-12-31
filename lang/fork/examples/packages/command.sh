#!/bin/bash
# bash command.sh GAUCHO...: the same two-version project as check.sh, through the command a person
# types: gaucho package lock, verify and check, run in the project's folder.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
gaucho=("$@")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
g() { git -C bank -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false "$@"; }
n=0
pass() { n=$((n + 1)); echo "ok $n $*"; }
yes() { "${gaucho[@]}" package "$@" >out 2>err || { echo "refused: package $*: $(cat err)" >&2; exit 1; }; }
# no WORDS COMMAND...: refused with exit 1, WORDS in the refusal, nothing on stdout
no() {
  local want=$1 rc=0; shift
  "${gaucho[@]}" package "$@" >out 2>err || rc=$?
  [[ $rc = 1 && ! -s out ]] && grep -qF -- "$want" err || { echo "package $*: exit $rc, wanted '$want': $(cat out err)" >&2; exit 1; }
}
git init -q bank
echo 'data Account = Account Nat' >bank/account.gh; g add -A; g commit -qm v1
c1=$(g rev-parse HEAD); t1=$(g rev-parse 'HEAD^{tree}'); b1=$(g rev-parse HEAD:account.gh)
echo 'data Account = Account Nat Text' >bank/account.gh; g add -A; g commit -qm v2
c2=$(g rev-parse HEAD); t2=$(g rev-parse 'HEAD^{tree}'); b2=$(g rev-parse HEAD:account.gh)
mkdir app; cp "$here/side.gh" "$here/mixed.gh" "$here/names.gh" app/
cd app
no 'no gaucho.toml' lock
cat >gaucho.toml <<TOML
[package]
name = "app"
version = "1.0.0"

[dependencies]
old = { git = "../bank", commit = "$c1", tree = "$t1" }
new = { git = "../bank", commit = "$c2", tree = "$t2" }
TOML
no 'run gaucho package lock first' check side.gh
yes lock; said=$(cat out); cp gaucho.lock ../first; yes lock; cmp gaucho.lock ../first
[[ $(grep -c '^source' gaucho.lock) = 2 ]]; pass "lock: $said"
yes verify; pass "verify: $(cat out)"
yes check side.gh; [[ $(cat out) = ok ]]; pass "both versions side by side checked"
yes source side.gh; yes source names.gh; cp out ../names; no 'mixed.gh:7:' source mixed.gh
grep -qF -- '-- Café: Old_Account.Account stays as written here, and in "Old_Account.Account".' ../names
grep -qF '"Old_Account.Account é "' ../names; [[ $(grep -c '^data' ../names) = 2 ]]
pass "written out as one program, text and comments untouched; a refused one writes nothing"
no 'mixed.gh:7:' check mixed.gh; pass "one version where the other is asked refused: $(cat err)"
cp gaucho.toml ../toml
sed "s/$c1/$c2/; s/$t1/$t2/" ../toml >gaucho.toml
no 'does not match' verify; no 'does not match' check side.gh; cp ../toml gaucho.toml
pass "a changed version refused until locked again"
sed '/^version/a\
build = "make"
' ../toml >gaucho.toml
no 'would run code' lock; cmp gaucho.lock ../first; cp ../toml gaucho.toml
pass "build script refused, lock left as it was: $(cat err)"
cp -R "$here/parts" ../parts; cp gaucho.toml gaucho.lock ../parts/; cd ../parts
yes check parts.gh; [[ $(cat out) = ok ]]; no 'several files' source parts.gh
sed 's/Old_Account.Account n ->/New_Account.Account n why ->/' "$here/parts/bank/move.gh" >bank/move.gh
no 'bank/move.gh:8:' check parts.gh; sed '/^import bank.show/s/shown/hidden/' "$here/parts/parts.gh" >other.gh
no 'other.gh:3:' check other.gh; cd ../app
pass "a program in three files, lent a folder, checked; mistakes named by file: $(cat ../parts/err)"
cd ..; f=bank/.git/objects/${b1:0:2}/${b1:2}; chmod u+w "$f"; cp "bank/.git/objects/${b2:0:2}/${b2:2}" "$f"; cd app
no "corrupt object $b1" verify; no "corrupt object $b1" check side.gh; no "corrupt object $b1" lock; cmp gaucho.lock ../first
pass "tampered library refused: $(cat err)"
[[ $(ls -A | tr '\n' ' ') = 'err gaucho.lock gaucho.toml mixed.gh names.gh out side.gh ' ]]; pass "nothing left behind"
echo "gaucho package: $n checks passed"
