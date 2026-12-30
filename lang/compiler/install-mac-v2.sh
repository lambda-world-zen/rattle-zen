#!/bin/bash
# Rattle for Apple silicon Macs, in one command:
#   curl -fsSL https://huggingface.co/buckets/miguelemosreverte/mr-pinpin-archive/resolve/rattle/3237c1496bb7566637d2bacf51c67d8c984d4e56/mac-v2/install.sh | bash
# Installs the compiler, the validator, the prebuilt standard library and the rattle-mac helper into ./rattle-mac-v2
# (or the folder given as the first argument), with the compiler whose incremental rebuilds make Mac programs.
# Every download is checked against its SHA-256. Then it builds and runs the folder-permission program both ways.
set -euo pipefail
export LC_ALL=C
[[ $(uname -sm) = 'Darwin arm64' ]] || { echo "Requires an Apple silicon Mac"; exit 1; }
dest=${1:-"$PWD/rattle-mac-v2"}
[[ ! -e $dest && ! -L $dest ]] || { echo "$dest already exists"; exit 1; }
base=https://huggingface.co/buckets/miguelemosreverte/mr-pinpin-archive/resolve/rattle/3237c1496bb7566637d2bacf51c67d8c984d4e56
tmp=$(mktemp -d "$(dirname "$dest")/.rattle.XXXXXXXX"); trap 'rm -rf "$tmp"' EXIT
get() { curl --proto '=https' --proto-redir '=https' -fsSL --retry 3 "$base/$1" -o "$tmp/${1##*/}"; echo "$2  $tmp/${1##*/}" | shasum -a 256 -c - >/dev/null; }
get mac-v1/install.sh d02c7e9d73a3005166b19544d52597cc319e830c5749a79271884e103fe0f0fd
get mac-v2/rattle-aarch64-macos 8fb2ba0bb523929fd30d1b4f2ce57b57423108b49649cd0da80c0ce3863c177f
get mac-v2/check-incremental.sh bb9db9824f905f4b801b084c917c5c64b8a70d70eda015231cf0bc5646fe7751
echo "Installing compiler, validator and prebuilt standard library"
bash "$tmp/install.sh" "$tmp/kit" | tail -1
install -m 755 "$tmp/rattle-aarch64-macos" "$tmp/kit/rattle-aarch64-macos/rattle"
cp "$tmp/check-incremental.sh" "$tmp/kit/"
( cd "$tmp/kit"
  echo "Helper builds with the prebuilt library, before and after an edit:"; bash check.sh | tail -1
  echo "Incremental rebuilds in one compiler process:"
  bash check-incremental.sh rattle-aarch64-macos/rattle rattle-aarch64-macos/library policy.rt )
mv "$tmp/kit" "$dest"
cat <<EOF
Installed in $dest
  build:                    $dest/rattle-mac --app main.rt -o app        (add -O3 for optimized)
  rebuild on every change:  $dest/rattle-aarch64-macos/rattle build --unproved --incremental --target aarch64-macos ...
  validator:                $dest/antt
EOF
