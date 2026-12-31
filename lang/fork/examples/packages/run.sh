#!/bin/bash
# bash run.sh GAUCHO: programs using two pinned versions of one library built and run by native Gaucho.
# GAUCHO is the kit's own command (gaucho-<key>/gaucho), with gaucho-package beside it.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
gaucho=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
g() { git -C bank -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false "$@"; }
git init -q bank
echo 'data Account = Account Nat' >bank/account.gh; g add -A; g commit -qm v1
old="commit = \"$(g rev-parse HEAD)\", tree = \"$(g rev-parse 'HEAD^{tree}')\""
echo 'data Account = Account Nat Text' >bank/account.gh; g add -A; g commit -qm v2
new="commit = \"$(g rev-parse HEAD)\", tree = \"$(g rev-parse 'HEAD^{tree}')\""
mkdir app; cp "$here"/{side,names}.gh app/; cd app
printf '[package]\nname = "app"\nversion = "1.0.0"\n\n[dependencies]\nold = { git = "../bank", %s }\nnew = { git = "../bank", %s }\n' "$old" "$new" >gaucho.toml
"$gaucho" package lock
for p in side:42 'names:Old_Account.Account é 42'; do
  f=${p%%:*}
  "$gaucho" package source "$f.gh" >"$f-whole.gh"
  said=$("$gaucho" run "$f-whole.gh" 2>err) || { cat err >&2; exit 1; }
  [[ $said = "${p#*:}" ]] || { echo "$f printed '$said', wanted '${p#*:}'" >&2; exit 1; }
  echo "ok $f: $said"
done
# The same library under a program in three files, which writes in the folder it is lent.
cp -R "$here/parts" ../parts; cp gaucho.toml gaucho.lock ../parts/; cd ../parts; mkdir in out
"$gaucho" package build parts.gh -o app >/dev/null 2>err || { cat err >&2; exit 1; }
said=$(env -i ./app "$PWD/in" "$PWD/out")
[[ $said = 'moved 42' && $(cat out/account.txt) = 'moved 42' && $(env -i ./app) = 'no folder was lent' ]] || { echo "parts printed '$said'" >&2; exit 1; }
echo "ok parts: $said, also in its folder; nothing written when no folder is lent"
