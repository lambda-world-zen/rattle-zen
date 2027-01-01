#!/bin/bash
# The native Remote peer on loopback, on the Mini, which keeps the seed: bash peer.sh [RELEASE_DIRECTORY]
# The seed builds stage one; stage one builds peer.gh (gaucho/remote/build.sh). A receiver paired with one caller
# serves six connections: a hello answered; a caller the receiver does not know refused; a hello with one byte
# altered refused when opened; a call whose root and two sources the receiver fetches; the same call again, which
# sends nothing; and a call from a cheating copy that alters an object, refused by its fingerprint. Then the
# cheating copy is the receiver and asks for an object outside the call's program, which the caller refuses.
# Then a receiver laid by receiver.sh and started by the launcher checks, builds, runs and answers: cold, again, with
# another input, and after a restart with nothing sent; a false identity, a false signature, a mistake and a program
# past its deadline get no answer. Last, an s caller hands one function to three paired receivers through std.cloud:
# two answer, each with its own input, and the place where nobody listens is a plain failure for its piece. The identity expected of fourth is the one the compiler in Rust gives it.
# Everything runs in a disposable copy; nothing is left listening or running.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../.." && pwd); export LC_ALL=C
release=${1:-/Volumes/TB4/zen-seed/candidate-838259b}; [[ -d $release ]] || { echo "no frozen seed at $release"; exit 76; }
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/gaucho-peer-check.XXXXXX")" && pwd -P)
trap 'kill $(jobs -p) 2>/dev/null || true; chmod -R u+rwX "$work"; rm -rf "$work"' EXIT
export TMPDIR=$work; std=$release/release/lang/std; mkdir "$work/copy" "$work/library"; cd "$work"
(cd "$root" && tar cf - gaucho lang seed tools) | tar xf - -C copy; touch copy/.disposable; bash copy/tools/gaucho-arm64-whole/lay.sh copy
cp copy/gaucho/std/{prelude,concurrent,host,integers,text}.gh library/   # the one gaucho build carries
bash copy/seed/build.sh "$release" copy/gaucho/compiler/main.gh "$work/one" > build.log 2>&1 || { grep -v ^note: build.log | tail -20; exit 1; }
cp -R copy/gaucho cheat; mkdir cheating; mv cheat cheating/gaucho; ln -s "$work/copy/tools" cheating/tools; ln -s "$work/copy/lang" cheating/lang; ln -s "$work/copy/seed" cheating/seed
swap() { FROM=$2 TO=$3 perl -0pi -e 's/\Q$ENV{FROM}\E/$ENV{TO}/' "cheating/gaucho/remote/$1"; grep -qF -- "$3" "cheating/gaucho/remote/$1" || { echo "FAIL the cheating copy was not changed: $1"; exit 1; }; }
swap link.gh 'import std.bytes (noBytes' 'import std.bytes (byteAt, noBytes'
swap link.gh '(seal outKey out f)' '(seal outKey out (if byteAt f 11 == 4 then append (slice f 0 (bytesLength f - 1)) (textBytes "#") else f))'
swap calls.gh '(NeedOf (Need id (arrayOf part arrayEmpty)))' '(NeedOf (Need id (arrayOf (placed (digest (textBytes "foreign")) part) arrayEmpty)))'
build() { perl -e 'alarm 600; exec @ARGV' bash "$1/gaucho/remote/build.sh" "$work/one" "$work/library" "$2"; }
mkdir hasty; cp -R copy/gaucho hasty/gaucho; ln -s "$work/copy/tools" hasty/tools; ln -s "$work/copy/lang" hasty/lang
FROM='small 30000' perl -0pi -e 's/\Q$ENV{FROM}\E/small 1500/' hasty/gaucho/remote/calls.gh; grep -qF 'small 1500' hasty/gaucho/remote/calls.gh || { echo 'FAIL the hasty copy was not changed'; exit 1; }
perl -e 'alarm 600; exec @ARGV' bash copy/gaucho/remote/receiver.sh "$work/one" "$work/library" "$work/folder"; ln -s folder/peer peer
build cheating "$work/cheat" & other=$!
build hasty "$work/hurry"; wait $other || { echo 'FAIL the cheating copy does not build'; exit 1; }
echo "stage one and the peer built in $SECONDS s, no Rust; imports: $(nm -uj peer | tr '\n' ' ')"
python3 -I - <<'P'
import hashlib, os, subprocess
R, C, U, K = (bytes([i]) * 32 for i in (0x52, 0x43, 0x55, 0x4b))
n = lambda k: os.urandom(32 * k)
one = bytes([1])
f = lambda b: len(b).to_bytes(4, "big") + b
texts = [b"twice : Nat -> Nat\ntwice n = n + n\n", b"fourth : Nat -> Nat\nfourth n = twice (twice n)\n"]
program = lambda ts: f(b"fourth") + f(b"ab" * 32) + f(b"n") + bytes([1]) + f(b"n" + (5).to_bytes(8, "big")) + bytes([0, 2]) + b"".join(map(f, ts))
def asks(entry, identity, out, inputs, ts):
    fields = [f(b"n" + v.to_bytes(8, "big")) if isinstance(v, int) else f(b"t" + v.encode()) for v in inputs]
    return f(entry.encode()) + f(identity.encode()) + f(out) + bytes([len(inputs)]) + b"".join(fields) + len(ts).to_bytes(2, "big") + b"".join(map(f, ts))
def identity(entry, ts):
    said = subprocess.run(["env", "-i", "./builder", "verify", entry, "".join(t.decode() + "\n" for t in ts)], cwd="folder", capture_output=True, text=True).stdout.split("\n")
    return said[1] if said[0] == "verified" else "0" * 64
four = "6962b51212f7ebd3f9c5573ae25dae760e4f9b57ffc16983b9fb3d77d55d3315"
if identity("fourth", texts) != four: print("WRONG identity of fourth:", identity("fourth", texts))
greet = [b"greet : Text -> Nat -> Text\ngreet who n = who ++ \" x\" ++ showNat n ++ \"\\n\"\n"]
spin = [b"spin : Nat -> Nat\nspin n = if n == 0 then 0 else spin (n + 1)\n"]
wrong = [b"wrong : Nat -> Nat\nwrong n = n ++ 1\n"]
for name, p in (("cold", asks("fourth", four, b"n", [5], texts)), ("other", asks("fourth", four, b"n", [1000000], texts)),
                ("greet", asks("greet", identity("greet", greet), b"t", ["\u00f1and\u00fa\nsecond line", 7], greet)),
                ("early", asks("greet", identity("greet", greet), b"n", ["a", 7], greet)), ("typed", asks("fourth", four, b"t", [5], texts)), ("wrong", asks("wrong", "0" * 64, b"n", [5], wrong)),
                ("spin", asks("spin", identity("spin", spin), b"n", [5], spin))):
    open(name + ".in", "wb").write(b"p" + C + one + R + K + n(1) + p)
# 300 sources: more than one message may name; and with long remarks, more bytes than one may hold.
many = [b"s0 : Nat -> Nat\ns0 n = n + 1\n"] + [b"s%d : Nat -> Nat\ns%d n = s%d (n + 1)\n" % (i, i, i - 1) for i in range(1, 300)]
wide = [b"-- " + b"%04d" % i + b"x" * 3000 + b"\n" + t for i, t in enumerate(many)]
open("many.in", "wb").write(b"p" + C + one + R + K + n(1) + asks("s299", identity("s299", many), b"n", [5], many))
open("wide.in", "wb").write(b"p" + C + one + R + K + n(1) + asks("s299", "ab" * 32, b"n", [5], wide))
open("nine.in", "wb").write(b"r" + R + one + C + K + n(9))
call, other = program(texts), program([texts[0], texts[1] + b"\n"])
names = [hashlib.sha256(b"gaucho-remote-source v1\n" + t).hexdigest() for t in texts]
root = "gaucho-remote-root v1\nentry fourth\nidentity " + "ab" * 32 + "\n" + "".join(f"source {h}\n" for h in names)
open("root", "w").write(hashlib.sha256(root.encode()).hexdigest()[:16])
open("receiver.in", "wb").write(b"r" + R + one + C + K + n(6))
open("single.in", "wb").write(b"r" + R + one + C + K + n(1))
open("caller.in", "wb").write(b"c" + C + one + R + K + n(1))
open("stranger.in", "wb").write(b"c" + U + one + R + K + n(1))
open("altering.in", "wb").write(b"x" + C + one + R + K + n(1))
for name, p in (("first", call), ("second", call), ("cheated", other), ("asked", call)): open(name + ".in", "wb").write(b"p" + C + one + R + K + n(1) + p)
open("cut.in", "wb").write(b"p" + C + one + R + K + n(1) + call[:-1])
open("spread.in", "wb").write(b"s" + C + bytes([3]) + (R + K) * 3 + n(3) + asks("fourth", four, b"n", [5, 6, 7], texts))
top = [b"top : Nat -> Nat\ntop n = n + 18446744073709551610\n"]
open("stops.in", "wb").write(b"s" + C + bytes([2]) + (R + K) * 2 + n(2) + asks("top", identity("top", top), b"n", [5, 6], top))
P
port=$(( 43000 + RANDOM % 2000 )); bad=0
up() { local n=0; until lsof -nP -iTCP:$port -sTCP:LISTEN > /dev/null 2>&1; do n=$((n + 1)); [[ $n -lt 200 ]] || { echo "WRONG nothing listens"; exit 1; }; sleep 0.1; done; }
perl -e 'alarm 120; exec @ARGV' ./peer --input --listen $port < receiver.in > receiver.out 2>&1 & r=$!
up
call() { perl -e 'alarm 60; exec @ARGV' "./$1" --input --connect 127.0.0.1:$port < "$2.in" 2>&1; }
expect() { if [[ $2 == "$3" ]]; then echo "ok    $1: $3"; else echo "WRONG $1: $3 (wanted $2)"; bad=1; fi; }
root=$(cat root); closed='no answer: connection: the other side closed'; session='session with 4343434343434343:'
not="not built: fourth of root $root: 2 sources here,"; yet='; this receiver has no builder'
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
up
expect "need outside the call" "refused the receiver's request: mismatch: need outside the call's graph" "$(call peer asked)"
wait $r || true
expect "cheating receiver" "$session call ended: connection: the other side closed" "$(head -1 cheat.out)"
perl -e 'alarm 120; exec @ARGV' ./peer --input --listen $port < single.in > cut.out 2>&1 & r=$!
up
expect "program cut short" "the program on standard input is cut short or malformed" "$(call peer cut)"
wait $r || true
lent() { perl -e 'alarm 200; exec @ARGV' "$work/folder/launch" "$work/folder/builder" "$work/folder" "$work/folder/peer" --input --listen $port < "$1.in" > "$1.out" 2>&1 & r=$!; up; }
timed() { local s=$(perl -MTime::HiRes=time -e 'print time') v; v=$(call peer "$2"); echo "      $2 in $(perl -MTime::HiRes=time -e "printf '%.2f', time - $s") s"; expect "$1" "$3" "$v"; }
lent nine
timed "cold call answered" cold "sent 3 objects; answered 20"
timed "same call again" cold "sent 0 objects; answered 20"
timed "another input" other "sent 0 objects; answered 4000000"
expect "false signature, not kept" "sent 2 objects; refused: the call's signature is not greet's" "$(call peer early)"
timed "text and a number" greet $'sent 0 objects; answered ñandú\nsecond line x7'
expect "false identity" "sent 1 objects; refused: fourth here is #6962b51212f7ebd3, not the #abababababababab its root claims" "$(call peer first)"
expect "false signature" "sent 0 objects; refused: the call's signature or input is not the entry's" "$(call peer typed)"
expect "a mistake in the source" "sent 2 objects; refused: error: ++: expected Text, found Nat" "$(call peer wrong)"
expect "past its deadline" "sent 2 objects; the program ran past its deadline" "$(call hurry spin)"
wait $r || true; sed 's/^/      receiver: /' nine.out
expect "receiver ends" "served 9 connections" "$(tail -1 nine.out)"
expect "builds kept" "3" "$(ls folder/kept/* | grep -c .)"
lent single
timed "after a restart" cold "sent 0 objects; answered 20"
wait $r || true
lent single
timed "300 sources, asked for in parts" many "sent 301 objects; answered 305"
wait $r || true
lent single
timed "300 sources kept" many "sent 0 objects; answered 305"
wait $r || true
perl -e 'alarm 120; exec @ARGV' ./peer --input --listen $port < single.in > wide.out 2>&1 & r=$!
up
expect "300 sources of 3 KB, more than a message holds" "sent 301 objects; not built: s299 of root ROOT: 300 sources here, 301 objects fetched$yet" "$(call peer wide | sed 's/root [0-9a-f]\{16\}/root ROOT/')"
wait $r || true
# One program handed to three paired receivers at three lent places, each with its own input; nobody listens at the third.
cp -R folder folder2
lentAt() { perl -e 'alarm 200; exec @ARGV' "$work/$1/launch" "$work/$1/builder" "$work/$1" "$work/$1/peer" --input --listen $2 < single.in > "$3.out" 2>&1 & }
lentAt folder $((port + 1)) north; a=$!; lentAt folder2 $((port + 2)) south; b=$!
for p in $((port + 1)) $((port + 2)); do n=0; until lsof -nP -iTCP:$p -sTCP:LISTEN > /dev/null 2>&1; do n=$((n + 1)); [[ $n -lt 200 ]] || { echo "WRONG nothing listens at $p"; exit 1; }; sleep 0.1; done; done
got=$(perl -e 'alarm 90; exec @ARGV' ./peer --input --connect 127.0.0.1:$((port + 1)) --connect 127.0.0.1:$((port + 2)) --connect 127.0.0.1:$((port + 3)) < spread.in 2>&1)
expect "three pieces, nobody at the third place" $'piece 0: 20\npiece 1: 24\npiece 2: failed: 2 gave no answer (asked 4 times)' "$got"
wait $a || true; wait $b || true
expect "the first receiver" "served 1 connections" "$(tail -1 north.out)"
expect "the second receiver" "served 1 connections" "$(tail -1 south.out)"
# A piece that stops while it runs there is told as that, with what happened and the line, not as a node that refused.
lentAt folder $((port + 4)) north; a=$!; lentAt folder2 $((port + 5)) south; b=$!
for p in $((port + 4)) $((port + 5)); do n=0; until lsof -nP -iTCP:$p -sTCP:LISTEN > /dev/null 2>&1; do n=$((n + 1)); [[ $n -lt 200 ]] || { echo "WRONG nothing listens at $p"; exit 1; }; sleep 0.1; done; done
got=$(perl -e 'alarm 90; exec @ARGV' ./peer --input --connect 127.0.0.1:$((port + 4)) --connect 127.0.0.1:$((port + 5)) < stops.in 2>&1)
expect "one answer, and one that stopped there says why" $'piece 0: 18446744073709551615\npiece 1: failed: 1 ran it, and it stopped there: this sum is larger than the largest number, 18446744073709551615 (line 2 of the program sent)' "$got"
wait $a || true; wait $b || true
pgrep -f "$work/folder/kept" > /dev/null && { echo "WRONG a program still runs"; bad=1; }
lsof -nP -iTCP:$port -sTCP:LISTEN >/dev/null 2>&1 && { echo "WRONG still listening"; bad=1; }
[[ $bad == 0 ]] && echo 'all as expected'
exit $bad
