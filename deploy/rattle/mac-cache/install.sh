#!/bin/bash
set -euo pipefail
export LC_ALL=C
[[ $(uname -sm) = 'Darwin arm64' ]] || { echo "Requires Apple silicon macOS"; exit 1; }
python3 -V
dest=${1:-"$PWD/rattle-mac-v1"}
[[ ! -e $dest && ! -L $dest ]] || { echo "Destination already exists"; exit 1; }
base=https://huggingface.co/buckets/miguelemosreverte/mr-pinpin-archive/resolve/rattle/3237c1496bb7566637d2bacf51c67d8c984d4e56
tmp=$(mktemp -d "$(dirname "$dest")/.rattle.XXXXXXXX")
trap 'rm -rf "$tmp"' EXIT
(
cd "$tmp"
get() {
    curl --proto '=https' --proto-redir '=https' -fsSL --retry 3 "$base/$1" -o "${1##*/}"
    echo "$2  ${1##*/}" | shasum -a 256 -c -
}
get mac-v1/mac-stdlib.tar.gz d8970015d21753007049ff9f6f38399f7805d1dfa00de1042519ddf59b2267c4
get rattle-aarch64-macos.tar.gz 419eed274361fb709d0d9cb13dd4718f0d284d323d73b8b363168be2ce5ec7f1
get antt-aarch64-macos 7efc27e1a4e8a4a35a9f8cb5ad80fc58facd6864d7cfe2e3cfac565404911f70
tar xzf mac-stdlib.tar.gz
tar xzf rattle-aarch64-macos.tar.gz -C mac-stdlib
mv antt-aarch64-macos mac-stdlib/antt
chmod +x mac-stdlib/antt
unset RATTLE_CACHE RATTLE_KIT
mac-stdlib/antt --help > /dev/null
bash mac-stdlib/check.sh
)
mv "$tmp/mac-stdlib" "$dest"
echo "Installed in $dest"
