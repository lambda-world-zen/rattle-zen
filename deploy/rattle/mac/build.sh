#!/bin/bash
# build.sh: rebuilds the fixed Mac compiler from source, as it was built for mac-v2.
#   1. On x86-64 Linux with GNU tools and bash 4 (here, the VPS): bash build.sh prepare WORK
#      fetches the port's source, applies arm64-translator.patch and incremental-target.patch, writes the three
#      generated crates with the published x86-64 validator, and writes WORK/fork/rattle/build/mac-args.
#   2. Copy WORK to the Mac at the same path, or rewrite the paths in build/mac-args, then on the Mac:
#      bash build.sh compile WORK
#      compiles the compiler with the published Mac compiler (about 1.5 GB of memory, a few seconds).
# macOS ships bash 3.2 and BSD sed and find, which the port's bootstrap scripts can't use; that is the only reason
# for the split. Nothing from Linux ends up in the Mac compiler except those generated sources and that list.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd -P); step=$1; W=$(mkdir -p "$2" && cd "$2" && pwd -P)
base=https://huggingface.co/buckets/miguelemosreverte/mr-pinpin-archive/resolve/rattle/3237c1496bb7566637d2bacf51c67d8c984d4e56
fork=31a6c67d5a6d033e9030105f54adb5ca9afe2735   # github.com/qubitpage/rattle-windows, 22 Dec 2026, as in ../arm64.sh
cd "$W"
case $step in
prepare)
  curl -fsSL -o fork.tgz https://codeload.github.com/qubitpage/rattle-windows/tar.gz/$fork
  mkdir fork; tar xzf fork.tgz --strip-components=1 -C fork; rm fork.tgz
  mkdir -p bin; curl -fsSL -o bin/antt $base/antt-x86_64-linux; chmod +x bin/antt
  echo "3d369b66a834c6f118e9ccf3cd6b7e1183a15563a500aa9079fabfffc347aebe  bin/antt" | sha256sum -c -
  cd fork/rattle
  patch -p0 compiler/backend/arm64/src/lib.rt < "$here/../arm64-translator.patch"
  patch -p0 < "$here/incremental-target.patch"
  PATH=$W/bin:$PATH bash -c 'set -eo pipefail; source bootstrap/steps.sh; generate_sources'
  mkdir -p build/tmp
  TMPDIR=$PWD/build/tmp ARGS_FILE=$PWD/build/mac-args TARGET=aarch64-macos \
    bash compiler/cli/windows/make.sh "" "$W/out/rattle" "";;
compile)
  [ "$(uname -sm)" = "Darwin arm64" ]
  curl -fsSL -o kit.tgz $base/rattle-aarch64-macos.tar.gz
  echo "419eed274361fb709d0d9cb13dd4718f0d284d323d73b8b363168be2ce5ec7f1  kit.tgz" | shasum -a 256 -c -
  mkdir -p kit out; tar xzf kit.tgz --strip-components=1 -C kit; rm kit.tgz
  (cd fork/rattle && ../../kit/rattle @build/mac-args)
  file out/rattle; shasum -a 256 out/rattle;;
esac
