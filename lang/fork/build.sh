#!/bin/bash
# Builds the forked Rattle compiler's bootstrap command twice from the pinned fork: once as it is and
# once with Gaucho (gaucho/ as compiler/gaucho, plus dispatch.patch). No proofs: the kit's compiler
# builds every crate --unproved, as stage 1 of the fork's own bootstrap does.
#   lang/fork/build.sh FORK_CHECKOUT KIT_RATTLE ANTT WORK
# FORK_CHECKOUT is a git checkout of the repository in PIN; WORK gets base/ and gaucho/.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
fork=$(realpath "$1"); kit=$(realpath "$2"); antt=$(realpath "$3"); work=$(realpath -m "$4")
commit=$(awk '$1 == "commit" { print $2 }' "$here/PIN")
mkdir -p "$work"

tree() {  # tree NAME: a clean copy of the pinned commit
  rm -rf "$work/$1"; mkdir -p "$work/$1/src"
  git -C "$fork" archive "$commit" | tar x -C "$work/$1/src"
}

stage1() {  # stage1 NAME: the bootstrap command, built by the kit
  (
    cd "$work/$1/src/rattle"
    mkdir -p build/cargo/release "$work/$1/out"
    install -m 755 "$antt" build/cargo/release/antt
    source bootstrap/steps.sh
    export ANTT_CACHE_DIR=$work/$1/antt-cache
    generate_sources
    bootstrap/mounts/generate.sh
    compile "$kit" "$work/$1/out" compiler/cli/bootstrap
    link "$kit" "$work/$1/out" bootstrap
  )
  sha256sum "$work/$1/out/bootstrap"
}

tree base
tree gaucho
cp -r "$here/gaucho" "$work/gaucho/src/rattle/compiler/gaucho"
# lower.rs embeds the fiber runtime, and include_str! reads only inside the crate.
mkdir -p "$work/gaucho/src/rattle/compiler/gaucho/src/runtime"
cp "$here/../runtime/fiber/"{fiber,io}.rt "$here/../runtime/host/"{host,glue}.rt "$work/gaucho/src/rattle/compiler/gaucho/src/runtime/"
cp "$here/../std/runtime/std.rt" "$work/gaucho/src/rattle/compiler/gaucho/src/runtime/"
cp "$here/adapter.rt" "$work/gaucho/src/rattle/compiler/driver/src/modules/adapter.rt"
patch -d "$work/gaucho/src" -p1 --forward < "$here/dispatch.patch"
stage1 base
stage1 gaucho

# Whole-program checks read both Gaucho sources beside the bootstrap executable.
library=$work/gaucho/out/library/gaucho
mkdir -p "$library"
cp "$here/../std/typeclass/"{prelude,concurrent}.rz "$here/../std/integers/integers.gh" "$here/../std/text/text.gh" "$here/../std/host/host.gh" "$library/"
