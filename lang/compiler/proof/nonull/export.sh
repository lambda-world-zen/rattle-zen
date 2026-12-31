#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
lang=$(cd "$here/../../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/runtime"
cp "$lang"/fork/gaucho/src/*.rs "$work/"
cp "$lang"/runtime/fiber/{fiber,io}.rt "$lang"/runtime/host/{host,glue}.rt "$work/runtime/"
cp "$lang/std/runtime/std.rt" "$work/runtime/"
cp "$here/export.rs" "$work/main.rs"
out=${1:?output executable}
command -v rustc >/dev/null || export PATH="$HOME/.cargo/bin:$PATH"
if command -v rustc >/dev/null; then
  rustc --edition 2021 -Awarnings "$work/main.rs" -o "$out"
  exit
fi
# The server, the only host with the x86 prover, has no rustc: build the same source as a Rust
# dialect crate with its x86 Rattle kit. The dialect has no include! or #[path], so check.rs is
# placed inline and its matrix module beside it where the dialect looks for it.
kit=${RATTLE_X86_KIT:-/mnt/data/zen-rattle/x86/rattle-x86_64-linux}
std=${RATTLE_X86_STD:-/mnt/data/zen-rattle/x86-std}
awk '
  BEGIN { print "#![dialect(Rust)]"; print "#![targets(\"x86_64-linux\")]" }
  NR == FNR {
    if ($0 !~ /^[[:space:]]*#\[path = "matrix[.]rs"\][[:space:]]*$/) lines[++n] = $0
    next
  }
  /^[[:space:]]*include!\("check[.]rs"\);[[:space:]]*$/ {
    included++
    sub(/include!.*/, "")
    printf "%s", $0
    for (i = 1; i <= n; i++) print lines[i]
    next
  }
  { print }
  END {
    if (included != 1 || !n) {
      print "export.rs must include check.rs once" > "/dev/stderr"
      exit 1
    }
  }
' "$work/check.rs" "$work/main.rs" > "$work/main.rt"
mkdir "$work/check"
cp "$work/matrix.rs" "$work/check/matrix.rt"
crates=(); for c in core os access global alloc heap std; do crates+=("$c=$std/$c.rti"); done
TMPDIR=$work "$kit/rattle" build --unproved -O3 --crate-name export --output "$out" \
  --library-crates core,os,access,global,alloc,heap,std "${crates[@]}" "export=$work/main.rt,core,std" >&2
