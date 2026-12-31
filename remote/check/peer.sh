#!/bin/bash
# The native Remote peer on loopback, on the Mini, which keeps the seed: bash peer.sh [RELEASE_DIRECTORY]
# The seed builds stage one; stage one builds peer.gh (gaucho/remote/build.sh). A receiver paired with one caller
# serves six connections: a hello answered; a caller the receiver does not know refused; a hello with one byte
# altered refused when opened; a call whose root and two sources the receiver fetches; the same call again, which
# sends nothing; and a call from a cheating copy that alters an object, refused by its fingerprint. Then the
# cheating copy is the receiver and asks for an object outside the call's program, which the caller refuses.
# Everything runs in a disposable copy; nothing is left listening.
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
cp -R copy/gaucho cheat; mkdir cheating; mv cheat cheating/gaucho; ln -s "$work/copy/tools" cheating/tools; ln -s "$work/copy/lang" cheating/lang; ln -s "$work/copy/seed" cheating/seed
swap() { FROM=$2 TO=$3 perl -0pi -e 's/\Q$ENV{FROM}\E/$ENV{TO}/' "cheating/gaucho/remote/$1"; grep -qF -- "$3" "cheating/gaucho/remote/$1" || { echo "FAIL the cheating copy was not changed: $1"; exit 1; }; }
swap link.gh 'import remote.bytes (noBytes' 'import remote.bytes (byteAt, noBytes'
swap link.gh '(seal outKey out f)' '(seal outKey out (if byteAt f 11 == 4 then cat (slice f 0 (bytesLength f - 1)) (textBytes "#") else f))'
swap calls.gh 'Need id (arrayOf hs arrayEmpty)' 'Need id (arrayOf (placed (digest (textBytes "foreign")) hs) arrayEmpty)'
build() { perl -e 'alarm 600; exec @ARGV' bash "$1/gaucho/remote/build.sh" "$work/one" "$work/library" "$2"; }
build cheating "$work/cheat" & other=$!
build copy "$work/peer"; wait $other || { echo 'FAIL the cheating copy does not build'; exit 1; }
echo "stage one and the peer built in $SECONDS s, no Rust; imports: $(nm -uj peer | tr '\n' ' ')"
python3 -I - <<'P'
import hashlib, os
R, C, U, K = (bytes([i]) * 32 for i in (0x52, 0x43, 0x55, 0x4b))
n = lambda k: os.urandom(32 * k)
f = lambda b: len(b).to_bytes(4, "big") + b
texts = [b"twice : Nat -> Nat\ntwice n = n + n\n", b"fourth : Nat -> Nat\nfourth n = twice (twice n)\n"]
program = lambda ts: f(b"fourth") + f(b"ab" * 32) + f(b"n") + bytes([1]) + f(b"n" + (5).to_bytes(8, "big")) + bytes([2]) + b"".join(map(f, ts))
call, other = program(texts), program([texts[0], texts[1] + b"\n"])
names = [hashlib.sha256(b"gaucho-remote-source v1\n" + t).hexdigest() for t in texts]
root = "gaucho-remote-root v1\nentry fourth\nidentity " + "ab" * 32 + "\n" + "".join(f"source {h}\n" for h in names)
open("root", "w").write(hashlib.sha256(root.encode()).hexdigest()[:16])
one = bytes([1])
open("receiver.in", "wb").write(b"r" + R + one + C + K + n(6))
open("single.in", "wb").write(b"r" + R + one + C + K + n(1))
open("caller.in", "wb").write(b"c" + C + one + R + K + n(1))
open("stranger.in", "wb").write(b"c" + U + one + R + K + n(1))
open("altering.in", "wb").write(b"x" + C + one + R + K + n(1))
for name, p in (("first", call), ("second", call), ("cheated", other), ("asked", call)): open(name + ".in", "wb").write(b"p" + C + one + R + K + n(1) + p)
open("cut.in", "wb").write(b"p" + C + one + R + K + n(1) + call[:-1])
P
port=$(( 43000 + RANDOM % 2000 )); bad=0
perl -e 'alarm 120; exec @ARGV' ./peer --input --listen $port < receiver.in > receiver.out 2>&1 & r=$!
sleep 1
call() { perl -e 'alarm 60; exec @ARGV' "./$1" --input --connect 127.0.0.1:$port < "$2.in" 2>&1; }
expect() { if [[ $2 == "$3" ]]; then echo "ok    $1: $3"; else echo "WRONG $1: $3 (wanted $2)"; bad=1; fi; }
root=$(cat root); closed='no answer: connection: the other side closed'; session='session with 4343434343434343:'
not="not built: fourth of root $root: 2 sources here,"; yet='; this receiver does not build yet'
expect "hello" "the receiver takes frames up to 1048576 bytes" "$(call peer caller)"
expect "unknown caller" "refused: refused by the receiver: unknown peer" "$(call peer stranger)"
expect "altered hello" "$closed" "$(call peer altering)"
expect "first call" "sent 3 objects; $not 3 objects fetched$yet" "$(call peer first)"
expect "second call" "sent 0 objects; $not 0 objects fetched$yet" "$(call peer second)"
expect "altered object" "$closed" "$(call cheat cheated)"
wait $r || true
said=(); while IFS= read -r l; do said+=("$l"); done < receiver.out
expect "receiver, hello" "$session hello; closed" "${said[0]:-}"
expect "receiver, unknown" "refused: unknown peer 5555555555555555" "${said[1]:-}"
expect "receiver, altered" "$session frame refused: not authenticated by this session (altered or foreign)" "${said[2]:-}"
expect "receiver, first call" "$session fourth of root $root: 2 sources here, 3 objects fetched; closed" "${said[3]:-}"
expect "receiver, second call" "$session fourth of root $root: 2 sources here, 0 objects fetched; closed" "${said[4]:-}"
expect "receiver, altered object" "$session call ended: frame refused: object ROOT does not match its bytes" "$(sed 's/object [0-9a-f]\{64\} does/object ROOT does/' <<< "${said[5]:-}")"
expect "receiver ends" "served 6 connections" "${said[6]:-}"
perl -e 'alarm 120; exec @ARGV' ./cheat --input --listen $port < single.in > cheat.out 2>&1 & r=$!
sleep 1
expect "need outside the call" "refused the receiver's request: mismatch: need outside the call's graph" "$(call peer asked)"
wait $r || true
expect "cheating receiver" "$session call ended: connection: the other side closed" "$(head -1 cheat.out)"
perl -e 'alarm 120; exec @ARGV' ./peer --input --listen $port < single.in > cut.out 2>&1 & r=$!
sleep 1
expect "program cut short" "the program on standard input is cut short or malformed" "$(call peer cut)"
wait $r || true
lsof -nP -iTCP:$port -sTCP:LISTEN >/dev/null 2>&1 && { echo "WRONG still listening"; bad=1; }
[[ $bad == 0 ]] && echo 'all as expected'
exit $bad
