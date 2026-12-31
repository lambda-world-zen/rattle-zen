#!/bin/bash
# The Mach-O reader in Gaucho beside nm, otool and lipo, on the Mini, which keeps the seed:
#   bash gaucho/tools/macho/check/check.sh [RELEASE_DIRECTORY]
# Stage one (the compiler in gaucho/, built by the frozen seed) builds the reader through the signed driver; the reader
# then reads its own program object, the library, grants and scheduler objects, the linked reader and stage one itself,
# and must name the same architecture, libraries, defined and needed names as Apple's tools. Damaged copies must be
# refused, not read. Nothing in gaucho/ is changed.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../../.." && pwd); export LC_ALL=C
release=${1:-/Volumes/TB4/zen-seed/candidate-838259b}; [[ -d $release ]] || { echo "no frozen seed at $release"; exit 76; }
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho-macho.XXXXXX")" && pwd -P); trap 'chmod -R u+rwX "$work"; rm -rf "$work"' EXIT
export TMPDIR=$work; cd "$work"; mkdir copy
(cd "$root" && tar cf - gaucho seed tools/gaucho-arm64-whole tools/gaucho-arm64-std tools/gaucho-seed-manifest) | tar xf - -C copy; touch copy/.disposable; bash copy/tools/gaucho-arm64-whole/lay.sh copy
bash copy/seed/build.sh "$release" copy/gaucho/compiler/main.gh "$work/one" > build.log 2>&1 || { grep -v ^note: build.log | tail -20; exit 1; }
echo "stage one built by the seed in $SECONDS s"
mkdir src src/library; cp -R copy/gaucho/compiler/syntax copy/gaucho/std copy/gaucho/store copy/gaucho/tools/macho src/; cp copy/gaucho/std/{prelude,concurrent,host,integers,text}.gh src/library/
cp copy/gaucho/tools/macho/check/read.gh src/main.gh; echo 'object main.gh' > src/job
perl -e 'alarm 300; exec @ARGV' bash copy/gaucho/compiler/macho/build.sh "$work/one" src "$work/reader" > reader.log 2>&1 || { echo 'FAIL the reader does not build'; tail -20 reader.log; exit 1; }
echo "reader built"
mkdir lent out
# The objects the driver made for the reader, the reader itself and stage one.
for f in one.objects/std.o one.objects/host.o one.objects/scheduler.o reader one; do cp "$f" "lent/$(basename "$f")"; done
(cd src && printf 'object main.gh\n' > job); mkdir obj; env -i "$work/one" src obj > /dev/null 2>&1 || true
[[ -s obj/object.hex ]] && xxd -r -p obj/object.hex > lent/program.o
ls lent | grep -vx files > list; mv list lent/files
# Damaged: cut short, wrong magic, a symbol table pointing past the end.
head -c 20 lent/reader > lent/short; printf 'NOPE' | cat - <(tail -c +5 lent/reader) > lent/magic
perl -e '
my ($from, $to) = @ARGV; local $/; open F, "<:raw", $from or die; my $d = <F>; my $n = unpack "V", substr $d, 16, 4; my $at = 32; my $done = 0;
for (1 .. $n) { my ($cmd, $size) = unpack "VV", substr $d, $at, 8; if ($cmd == 2) { substr($d, $at + 8, 4) = pack "V", length($d) + 64; $done = 1; last } $at += $size }
die "no symbol table to spoil" unless $done; open T, ">:raw", $to or die; print T $d' lent/reader lent/past
printf 'short\nmagic\npast\n' >> lent/files
perl -e 'alarm 120; exec @ARGV' "$work/reader" lent out > said 2>&1 || true
bash "$here/compare.sh" "$work/said" "$work/lent"
