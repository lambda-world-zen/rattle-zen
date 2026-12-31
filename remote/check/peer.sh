#!/bin/bash
# The native Remote peer on loopback, on the Mini, which keeps the seed: bash peer.sh [RELEASE_DIRECTORY]
# The seed builds stage one; stage one builds peer.gh (gaucho/remote/build.sh). A receiver paired with one caller
# serves three connections: the paired caller completes the handshake and gets its sealed frame answered; a caller
# the receiver does not know is refused; the paired caller altering one byte of its sealed frame is refused when the
# frame is opened. Everything runs in a disposable copy; nothing is left listening.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../.." && pwd); export LC_ALL=C
release=${1:-/Volumes/TB4/zen-seed/candidate-838259b}; [[ -d $release ]] || { echo "no frozen seed at $release"; exit 76; }
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho-peer-check.XXXXXX")" && pwd -P)
trap 'kill $(jobs -p) 2>/dev/null || true; chmod -R u+rwX "$work"; rm -rf "$work"' EXIT
export TMPDIR=$work; std=$release/release/lang/std; mkdir "$work/copy" "$work/library"; cd "$work"
(cd "$root" && tar cf - gaucho lang seed tools) | tar xf - -C copy; touch copy/.disposable; bash copy/tools/gaucho-arm64-whole/lay.sh copy
cp "$std/typeclass/prelude.rz" library/prelude.gh; cp "$std/typeclass/concurrent.rz" library/concurrent.gh
cp "$std/host/host.gh" "$std/integers/integers.gh" "$std/text/text.gh" library/
bash copy/seed/build.sh "$release" copy/gaucho/compiler/main.gh "$work/one" > build.log 2>&1 || { grep -v ^note: build.log | tail -20; exit 1; }
perl -e 'alarm 600; exec @ARGV' bash copy/gaucho/remote/build.sh "$work/one" "$work/library" "$work/peer"
echo "stage one and the peer built in $SECONDS s, no Rust; imports: $(nm -uj peer | tr '\n' ' ')"
python3 -I - <<'P'
import os
R, C, U, K = (bytes([i]) * 32 for i in (0x52, 0x43, 0x55, 0x4b))
n = lambda k: os.urandom(32 * k)
open("receiver.in", "wb").write(b"r" + R + bytes([1]) + C + K + n(3))
open("caller.in", "wb").write(b"c" + C + bytes([1]) + R + K + n(1))
open("stranger.in", "wb").write(b"c" + U + bytes([1]) + R + K + n(1))
open("altering.in", "wb").write(b"x" + C + bytes([1]) + R + K + n(1))
P
port=$(( 43000 + RANDOM % 2000 )); bad=0
perl -e 'alarm 120; exec @ARGV' ./peer --input --listen $port < receiver.in > receiver.out 2>&1 & r=$!
sleep 1
call() { perl -e 'alarm 60; exec @ARGV' ./peer --input --connect 127.0.0.1:$port < "$1.in" 2>&1; }
expect() { if [[ $2 == "$3" ]]; then echo "ok    $1: $3"; else echo "WRONG $1: $3 (wanted $2)"; bad=1; fi; }
expect "paired caller" "sealed answer: answered: a sealed frame from the caller" "$(call caller)"
expect "unknown caller" "refused: refused by the receiver: unknown peer" "$(call stranger)"
expect "altered frame, caller side" "no answer: connection: the other side closed" "$(call altering)"
wait $r || true
said=(); while IFS= read -r l; do said+=("$l"); done < receiver.out
expect "receiver, paired" "session with 4343434343434343: opened \"a sealed frame from the caller\"" "${said[0]:-}"
expect "receiver, unknown" "refused: unknown peer 5555555555555555" "${said[1]:-}"
expect "receiver, altered" "session with 4343434343434343: frame refused: not authenticated by this session (altered or foreign)" "${said[2]:-}"
expect "receiver ends" "served 3 connections" "${said[3]:-}"
lsof -nP -iTCP:$port -sTCP:LISTEN >/dev/null 2>&1 && { echo "WRONG still listening"; bad=1; }
[[ $bad == 0 ]] && echo 'all as expected'
exit $bad
