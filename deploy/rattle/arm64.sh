#!/bin/bash
# Second phase, on the rented x86-64 machine: the arm64 compilers. Upstream makes programs for
# x86-64 Linux only, so the ARM code generator comes from an unofficial public fork, built here from
# its source by the upstream compiler of phase one. None of the fork's own binaries is used.
set -eo pipefail
upstream=/workspace/src/rattle/build/rattle
fork=31a6c67d5a6d033e9030105f54adb5ca9afe2735   # github.com/qubitpage/rattle-windows, 22 Dec 2026
cd /workspace; export PATH=$HOME/.cargo/bin:$PATH
test -x $upstream
if [ ! -d fork ]; then
 curl -fsSL --retry 3 -o fork.tar.gz https://codeload.github.com/qubitpage/rattle-windows/tar.gz/$fork
 mkdir fork.part; tar xzf fork.tar.gz --strip-components=1 -C fork.part; mv fork.part fork
fi
sha256sum fork.tar.gz
(cd fork/antt && rustup target add x86_64-unknown-linux-musl)
cd fork/rattle
if [ ! -x build/rattle ]; then
 # Upstream refuses the fork's library, which also names x86_64-windows as a target. So upstream builds only the
 # first stage, from a copy without that name; that first stage is the fork's own compiler, and it builds
 # stages 2 to 5 from the fork's sources as they are, through the rest of the fork's own bootstrap.sh.
 rm -rf /workspace/seed; mkdir /workspace/seed; cp -r ../x86-model /workspace/seed/; ln -s ../fork/antt /workspace/seed/antt
 cp -r . /workspace/seed/rattle
 awk '/^echo "Stage 1"$/{print; print "cp -r /workspace/seed/rattle/build/stage1/. build/stage1/"; skip=1} /^echo "Stage 2"$/{skip=0} !skip' bootstrap.sh > bootstrap-from-stage1.sh
 grep -q 'seed/rattle/build/stage1' bootstrap-from-stage1.sh && grep -q '^echo "Stage 5"\|for stage in 4 5' bootstrap-from-stage1.sh
 ( cd /workspace/seed/rattle; set -u; given=$upstream; source bootstrap/steps.sh
   rm -rf build/stage1; mkdir -p build/stage1; export ANTT_CACHE_DIR=$PWD/build/stage1/antt-cache
   echo "Stage 0"; build_antt --config profile.release.lto=false --config profile.release.codegen-units=16; generate_sources; bootstrap/mounts/generate.sh
   { grep -rlE '#!\[targets\([^)]*(windows|aarch64|macos)' library compiler || true; } | xargs -r sed -i -E '/#!\[targets\(/s/, *"[^"]*(windows|aarch64|macos)[^"]*"//g'
   compile $given build/stage1 compiler/cli/bootstrap; link $given build/stage1 bootstrap )
 bash bootstrap-from-stage1.sh $upstream
fi
# Two small additions to the port's translator, without which it can't translate the compiler itself.
if [ ! -x build/port/rattle ]; then
 patch -p0 compiler/backend/arm64/src/lib.rt < /workspace/arm64-translator.patch
 ( source bootstrap/steps.sh; export ANTT_CACHE_DIR=$PWD/build/stage1/antt-cache; mkdir -p build/port
   optimize $PWD/build/rattle build/port; link $PWD/build/rattle build/port rattle --image $image )
fi
mkdir -p out
kit() { # kit NAME: a folder that works alone, with the library's sources beside the compiler
 local k=out/rattle-$1; rm -rf $k; mkdir -p $k; cp ../LICENSE ../NOTICE $k/; cp NOTICE $k/NOTICE-rattle; cp -r library $k/library
}
for target in aarch64-linux aarch64-macos; do
 kit $target      # "" is the standard level: at -O3 one function of the compiler still has no ARM64 translation
 TARGET=$target bash compiler/cli/windows/make.sh $PWD/build/port/rattle $PWD/out/rattle-$target/rattle ""
 tar czf out/rattle-$target.tar.gz -C out rattle-$target
done
sha256sum out/rattle-*/rattle
