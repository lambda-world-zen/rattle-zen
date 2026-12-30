#!/bin/bash
# check-kit.sh KIT TARGET [HELLO]    A compiler kit must compile a small program on its own machine, and the program must run.
# TARGET: x86_64-linux, aarch64-linux or aarch64-macos. HELLO is the same program as the x86-64 compiler
# made it for this target; with it, the two must be equal byte for byte or the difference is printed.
set -euo pipefail
kit=$(cd "$1" && pwd -P); target=$2; hello=${3:+$(cd "$(dirname "$3")" && pwd -P)/$(basename "$3")}
t=$(mktemp -d); trap 'rm -rf -- "$t"' EXIT
# The source always says x86-64 Linux: the port translates what the compiler makes for that.
cat > "$t/hello.rt" <<'RT'
#![dialect(Rust)]
#![targets("x86_64-linux")]

fn main() {
    let sum: u64 = (1..=1000u64).filter(|n| n % 3 == 0).sum();
    println!("Hello from Rattle, {}", sum);
}
RT
libs=(); below=
for c in core os access global alloc heap std; do libs+=("$c=library/$c/src/lib.rt$below"); below="$below,$c"; done
# Only the fork knows --target; Anthropic's compiler makes x86-64 Linux programs and nothing else.
aim=(); [ "$target" = x86_64-linux ] || aim=(--target "$target")
cd "$kit"; start=$(date +%s)
./rattle build --unproved -O3 "${aim[@]}" --crate-name hello --output "$t/hello" \
 --library-crates core,os,access,global,alloc,heap,std "${libs[@]}" "hello=$t/hello.rt,core,std"
echo "compiled in $(($(date +%s)-start)) s"
said=$("$t/hello"); echo "$said"
[ "$said" = "Hello from Rattle, 166833" ]
if [ -n "$hello" ]; then cmp "$t/hello" "$hello" && echo "equal to the x86-64 compiler's" || true; fi
echo pass
