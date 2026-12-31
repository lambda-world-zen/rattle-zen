#!/bin/bash
# Build the Mac command with the existing mac-v2 compiler and AnTT.
# Usage: bash lang/fork/mac.sh EMPTY_WORK_DIRECTORY [KIT]
set -euo pipefail
[[ $(uname -sm) == 'Darwin arm64' ]]
here=$(cd "$(dirname "$0")" && pwd)
# Build the editor or package component on first use, keeping ordinary builds independent of them.
# Usage: bash mac.sh --lsp|--package GAUCHO_DIRECTORY KIT
if [[ ${1:-} == --lsp ]]; then
    home=$2
    stage=$(mktemp -d "$home/.lsp-XXXXXX")
    trap 'rm -rf "$stage"' EXIT
    cp -R "$here/gaucho/src" "$stage/server"
    cd "$stage/server"
    # The editor uses the object and type indexes, never the Git subprocess.
    sed -i '' '/^pub mod git;$/d' store/mod.rs
    # Rattle reads the root in its own language and .rs modules in its Rust dialect.
    sed -n '/^mod /p' lsp/main.rs >main.rt
    printf 'mod entry;\nfn main() { entry::main(); }\n' >>main.rt
    printf 'use crate::lsp;\n' >entry.rs
    sed -n '/^fn main()/,$p' lsp/main.rs | sed 's/^fn main()/pub fn main()/' >>entry.rs
    "$3/rattle-mac" --app "$PWD/main.rt" -o "$stage/gaucho-lsp"
    mv -f "$stage/gaucho-lsp" "$home/gaucho-lsp"
    exit 0
fi
if [[ ${1:-} == --package ]]; then
    home=$2
    stage=$(mktemp -d "$home/.package-XXXXXX")
    trap 'rm -rf "$stage"' EXIT
    cp -R "$here/gaucho/src" "$stage/package"
    cd "$stage/package"
    sed -n '/^mod /p' packages/cli.rs >main.rt
    printf 'fn main() { packages::command::main(); }\n' >>main.rt
    "$3/rattle-mac" --app "$PWD/main.rt" -o "$stage/gaucho-package"
    mv -f "$stage/gaucho-package" "$home/gaucho-package"
    exit 0
fi
launcher_dir=$here/../mac-cache
gaucho_std=$here/../std/typeclass
kit=$(cd "${2:-$HOME/Library/Caches/rattle-zen/mac-v2}" && pwd)
mkdir "$1"
cd "$1"
work=$PWD
# The published arm64 port at the mac-v2 build, including the two patches
# in deploy/rattle/mac/build.sh. Never track the fork's branch tip.
git init -q
port=$(awk '$1=="mac-port"{print $2}' "$here/PIN")
origin=$(awk '$1=="repository"{print $2}' "$here/PIN")
git fetch -q --depth=1 "${GAUCHO_MIRROR:-$origin}" "$port"
[[ $(git rev-parse FETCH_HEAD) == "$port" ]]
git checkout -q FETCH_HEAD -- rattle antt x86-model
git apply --exclude=rattle/compiler/cli/rattle/src/main.rt "$here/dispatch.patch"
cp -R "$here/gaucho" rattle/compiler/
# lower.rs embeds the fiber runtime, and include_str! reads only inside the crate.
mkdir -p rattle/compiler/gaucho/src/runtime
cp "$here/../runtime/fiber/"{fiber,io}.rt "$here/../runtime/host/"{host,glue}.rt rattle/compiler/gaucho/src/runtime/
cp "$here/../std/runtime/std.rt" rattle/compiler/gaucho/src/runtime/
cp "$here/adapter.rt" rattle/compiler/driver/src/modules/adapter.rt
cd rattle
# macOS bash 3 has no associative arrays. Walk the same dependency graph
# as bootstrap/steps.sh, using the full Bazel label as the visited key.
source bootstrap/steps.sh
crates() (
    seen=' '
    visit() {
        local dependency
        seen="$seen$1 "
        for dependency in $(dependencies "$1"); do
            case "$seen" in *" $dependency "*) ;; *) visit "$dependency";; esac
        done
        echo "$1"
    }
    visit "$1"
)
mkdir -p build/compiler/{backend/abi/tables/listings,cli/source-hash}/src
{
    cat compiler/backend/abi/tables/listings/line.rt
    "$kit/antt" nf --whole --no-cache compiler/backend/abi/tables/assembly/src/Print.antt text | tr -d '"'
} >build/compiler/backend/abi/tables/listings/src/lib.rt
find compiler library build/compiler/backend -type f \( -name '*.rs' -o -name '*.rt' \) |
    LC_ALL=C sort | xargs shasum -a 256 | shasum -a 256 | cut -c1-16 |
    bash compiler/cli/source-hash/quote.sh >build/compiler/cli/source-hash/src/lib.rt

# Reuse the port's source list and argument assembly. Do the two edits
# to build.rt in sed so building the command itself also needs no Python.
W=$PWD/build/mac
here=compiler/cli/windows
mkdir -p "$W/src/build"
recipe=$here/make.sh
sed -n '/^cp /,/^# The program/p' "$recipe" >"$W/part.sh"
source "$W/part.sh"
sed -i '' -e '/^mod whole;$/d' \
    -e '/^        Generator::Optimizing => {$/,/^        }$/d' \
    -e 's/Generator::Optimizing if is_unproved_only(arguments) =>/Generator::Optimizing =>/' "$W/src/build.rt"
sed -i '' '/^    if words.is_empty()/i\
    if let Some(outcome) = cli::gaucho::run(&words) { return outcome; }
' "$W/src/main.rt"
TARGET=aarch64-macos
ARGS_FILE=$W/args
rattle=$kit/rattle-aarch64-macos/rattle
mkdir "$work/rattle-aarch64-macos"
cp -R "$kit/rattle-aarch64-macos/library" "$work/rattle-aarch64-macos/"
library=$work/rattle-aarch64-macos/library/gaucho
mkdir -p "$library"
cp "$gaucho_std/prelude.rz" "$gaucho_std/concurrent.rz" "$gaucho_std/../integers/integers.gh" "$gaucho_std/../text/text.gh" "$gaucho_std/../host/host.gh" "$library/"
out=$work/rattle-aarch64-macos/rattle
level=
sed -n '/^args=()/,$p' "$recipe" >"$W/part.sh"
source "$W/part.sh"
file "$out"
# rustc records the input name in panic locations. Keep it independent of the checkout.
cd "$launcher_dir"
PATH="$HOME/.cargo/bin:$PATH" rustc --edition=2021 main.rs -o "$work/gaucho"
# Starts a program that was lent one other program to run (gaucho run --program).
cc -std=c11 -D_DARWIN_C_SOURCE -O1 "$launcher_dir/../runtime/host/launch.c" -o "$work/launch"
