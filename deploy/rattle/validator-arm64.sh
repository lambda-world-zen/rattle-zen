#!/bin/bash
# On the Mac mini: Rattle's validator (AnTT) for arm64, Mac and Linux. It is upstream's own code at the same
# revision as the compiler, not the fork's: it is ordinary Rust, so it needs no arm64 port.
set -eo pipefail
rev=3237c1496bb7566637d2bacf51c67d8c984d4e56; W=/Volumes/TB4/zen-rattle-validator
export PATH=$HOME/.cargo/bin:/opt/homebrew/bin:$PATH LC_ALL=C
mkdir -p $W/out; cd $W
if [ ! -d src ]; then mkdir src.part; curl -fsSL --retry 3 https://codeload.github.com/anthropics/rattle/tar.gz/$rev | tar xz --strip-components=1 -C src.part; mv src.part src; fi
cd src/antt; cat rust-toolchain.toml 2>/dev/null || true
echo "== Mac"; nice cargo build --release --package antt --target-dir $W/mac
cp $W/mac/release/antt $W/out/antt-aarch64-macos
# Built on the Mac for Linux (static, musl): the Mini's one running container machine belongs to a Zen node.
echo "== Linux"; T=aarch64-unknown-linux-musl; rustup target add $T
[ -d $W/zig ] || { python3 -m venv $W/zig; $W/zig/bin/pip -q install ziglang cargo-zigbuild; }          # a C compiler for Linux, kept in this folder
PATH=$W/zig/bin:$PATH nice cargo zigbuild --release --package antt --target $T --target-dir $W/linux
cp $W/linux/$T/release/antt $W/out/antt-aarch64-linux
echo "== Check"; for f in $W/out/antt-*; do file $f; shasum -a 256 $f; done
