#!/bin/bash
# Gaucho Remote peers on a Mac: the in-process check (two peers, each with its own folder, over socket
# pairs), then the gaucho-remote command over TCP between two isolated homes. Needs rustc and the
# mac-v2 kit (installed into the work folder when GAUCHO_KIT names none).
set -euo pipefail
[[ $(uname -sm) == 'Darwin arm64' ]]
export PATH="$HOME/.cargo/bin:$PATH"
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd)
work=$(mktemp -d "${ZEN_SCRATCH:-${TMPDIR:-/tmp}}/remote-peer.XXXXXX")
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$work"' EXIT
kit=${GAUCHO_KIT:-$HOME/Library/Caches/rattle-zen/mac-v2}
installing=
if [[ ! -x $kit/rattle-mac ]]; then
  kit=$work/kit
  mkdir "$work/home"
  env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin HOME="$work/home" TMPDIR="$work/home" LC_ALL=C \
    bash "$root/lang/compiler/install-mac-v2.sh" "$kit" </dev/null >"$work/install.log" 2>&1 || { tail -20 "$work/install.log"; exit 1; } &
  installing=$!
fi
build=$root/lang/fork/gaucho/src/remote/build.sh
compile() { local name=$1; shift; bash "$build" "$work/$name" "$@" 2>"$work/$name.log" || { grep -A12 '^error' "$work/$name.log"; exit 1; }; }
compile check "$here/check.rs" & b1=$!
compile gaucho-remote & b2=$!
mkdir "$work/peers" "$work/fibers"
# Wrong receivers, each of which must fail the fiber check at the named words.
wrong_receiver() { # NAME FILE SED
  mkdir -p "$work/wrong/$1/lang/fork/gaucho" "$work/wrong/$1/peers"
  # The libraries and runtimes whole: the compiler embeds files from several of their folders.
  cp -R "$root/lang/remote" "$root/lang/examples" "$root/lang/std" "$root/lang/runtime" "$work/wrong/$1/lang/"
  cp -R "$root/lang/fork/gaucho/src" "$work/wrong/$1/lang/fork/gaucho/"
  local f=$work/wrong/$1/lang/fork/gaucho/src/remote/$2
  sed "$3" "$f" >"$f.new"
  ! cmp -s "$f" "$f.new" || { echo "wrong receiver $1 changed nothing"; exit 1; }
  mv "$f.new" "$f"
  bash "$work/wrong/$1/lang/fork/gaucho/src/remote/build.sh" "$work/wrong/$1/check" "$here/check.rs" 2>"$work/wrong/$1/log" || { grep -A9 '^error' "$work/wrong/$1/log"; exit 1; }
}
wrong_receiver forgets-children program.rs 's/if left.is_empty() { pure(0) }/if true { pure(0) }/' & w1=$!
wrong_receiver kills-at-once sealed.rs 's/        if !fiber {/        if true {/' & w2=$!
wrong_receiver always-clean peer.rs 's/if clean { Event::Cleaned }/if clean || true { Event::Cleaned }/' & w3=$!
# Wrong copies of the sealed runner, for further down. All of these builds are independent.
sealed=$root/lang/fork/gaucho/src/remote/sealed.rs
mkdir "$work/seal"
variant() { # NAME SED
  mkdir "$work/seal/$1"; cp "$here/seal.rs" "$work/seal/$1/"
  sed -E "$2" "$sealed" >"$work/seal/$1/sealed.rs"
  ! cmp -s "$sealed" "$work/seal/$1/sealed.rs" || { echo "variant $1 changed nothing"; exit 1; }
  rustc --edition=2021 -O "$work/seal/$1/seal.rs" -o "$work/seal/$1/run" 2>"$work/seal/$1.log" || { cat "$work/seal/$1.log"; exit 1; }
}
variant keeps-environment 's/c\.env_clear\(\)\.current_dir/c.current_dir/' & v1=$!
variant keeps-descriptors 's/fcntl\(fd, 2, 1\);//' & v2=$!
variant keeps-network '/^\(deny default\)$/s/$/(allow network*)/' & v3=$!
variant keeps-processes '/^\(deny process-info\*\)$/d' & v4=$!
variant broken-profile 's/^\(deny default\)$/(deny defaul/' & v5=$!
for p in $w1 $w2 $w3 $v1 $v2 $v3 $v4 $v5 $b1 $b2 $installing; do wait "$p"; done
cc -O1 -Wall -Wno-infinite-recursion -o "$work/probe" "$root/tools/gaucho-confine/probe.c"
"$work/check" "$kit" "$work/fibers" "$here/fixtures" "$work/probe" fibers >"$work/fibers.log" 2>&1 & fibers=$!
wrongs=()
for v in forgets-children kills-at-once always-clean; do
  "$work/wrong/$v/check" "$kit" "$work/wrong/$v/peers" "$here/fixtures" "$work/probe" fibers >"$work/wrong/$v.log" 2>&1 & wrongs+=($!)
done
"$work/check" "$kit" "$work/peers" "$here/fixtures" "$work/probe" >"$work/main.log" 2>&1 & main=$!

# What a sealed program can reach: the probe of tools/gaucho-confine, open plainly and refused sealed by
# the command itself, and five wrong copies of the runner noticed.
echo secret >"$work/secret"
sleep 600 & other=$!
python3 -I - "$work" <<'PY' &
import os, socket, sys, time
w = sys.argv[1]
os.chdir(w)
t = socket.socket(); t.bind(("127.0.0.1", 0)); t.listen(50)
u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); u.bind(("127.0.0.1", 0))
x = socket.socket(socket.AF_UNIX); x.bind("s"); x.listen(50)
open("ports.tmp", "w").write(f"{t.getsockname()[1]} {u.getsockname()[1]}\n"); os.rename("ports.tmp", "ports")
time.sleep(600)
PY
listeners=$!
for _ in $(seq 100); do [[ -f $work/ports ]] && break; sleep 0.1; done
read -r tcp udp <"$work/ports"
ln -s "$work/s" /tmp/gr.$$; trap 'rm -f /tmp/gr.$$; kill $(jobs -p) 2>/dev/null || true; rm -rf "$work"' EXIT
try() { # OUTPUT [RUNNER...]
  local out=$1; shift
  GAUCHO_MARKER=1 "$@" "$work/probe" all "$work/secret" "$work" "$tcp" "$udp" /tmp/gr.$$ "$other" 9<"$work/secret" 2>"$work/$out.err" | cat >"$work/$out" || true; } # a sealed program can't write to a file, not even its own output
try plain
try sealed "$work/gaucho-remote" sealed-run 10
[[ $(grep -c ' open$' "$work/plain") -eq 24 ]] || { echo "a probe cannot tell:"; grep -v ' open$' "$work/plain"; exit 1; }
[[ $(grep -c ' refused ' "$work/sealed") -eq 24 && $(wc -l <"$work/sealed") -eq 24 ]] || { echo "sealed:"; grep -v ' refused ' "$work/sealed"; cat "$work/sealed.err"; exit 1; }
echo "sealed: 24 ways to the environment, descriptors, files, network, other programs and system services work plainly and are all refused"
for v in keeps-environment:environment-marker keeps-descriptors:descriptor keeps-network:tcp keeps-processes:process-arguments; do
  try unsealed "$work/seal/${v%%:*}/run" sealed-run 10
  grep -q "^${v#*:} open" "$work/unsealed" || { echo "wrong runner ${v%%:*} not noticed"; exit 1; }
done
code=0; said=$(set -o pipefail; "$work/seal/broken-profile/run" sealed-run 10 "$work/probe" three 2>&1 | cat) || code=$?
[[ $code -eq 125 ]] || { echo "broken profile: exit $code"; exit 1; }
echo "sealed: five wrong runners noticed; with a broken profile nothing starts"
kill $listeners $other 2>/dev/null; wait $listeners $other 2>/dev/null || true

# The command: two homes, paired out of band, a receiver on a local port and two calls to it.
r=$work/gaucho-remote
a=$work/home-a b=$work/home-b
id_a=$("$r" init "$a")
id_b=$("$r" init "$b")
"$r" pair "$a" "$b"
(cd "$work"; exec "$r" serve home-b 127.0.0.1:0 "$kit" 8) 2>"$work/serve.log" & # a home named from where one stands
serving=$!
for _ in $(seq 100); do [[ -s $b/address ]] && break; sleep 0.1; done
address=$(cat "$b/address")
fx=$here/fixtures
out=$("$r" call "$a" "$address" "$id_b" "$fx/step.gh,$fx/twice.gh" twice 21 2>"$work/call1.log")
[[ $out == 84 ]] || { cat "$work/call1.log"; echo "first call printed $out"; exit 1; }
out=$("$r" call "$a" "$address" "$id_b" "$fx/step.gh,$fx/twice.gh" twice 100 2>"$work/call2.log")
[[ $out == 400 ]] || { cat "$work/call2.log"; echo "second call printed $out"; exit 1; }
printf 'abc' >"$work/file"
object=$("$r" allow "$b" "$id_a" "$work/file" 100 20000)
out=$("$r" call "$a" "$address" "$id_b" "$fx/read.gh" total "$object:100:30000" 0 2>"$work/call3.log")
[[ $out == 294 ]] || { cat "$work/call3.log" "$work/serve.log"; echo "granted read printed $out"; exit 1; }
"$r" revoke "$b" "$id_a" "$object"
! "$r" call "$a" "$address" "$id_b" "$fx/read.gh" total "$object:100:30000" 0 2>"$work/call4.log"
grep -q 'does not allow that object' "$work/call4.log" || { cat "$work/call4.log"; exit 1; }
! "$r" call "$a" "$address" "$id_b" "$fx/read.gh" total 0 2>"$work/call5.log"
grep -q 'connection\|reads 1 objects\|not a grant' "$work/call5.log" || { cat "$work/call5.log"; exit 1; }
"$r" call "$a" "$address" "$id_b" "$fx/step.gh,$fx/twice.gh" twice 1 >/dev/null 2>&1
# Changing one's mind, and a caller ended with its call under way: both release what the call held.
held=$root/lang/examples/remote/held.gh
[[ $("$r" call "$a" "$address" "$id_b" "$held" held 0 21 2>"$work/call7.log") == 42 ]] # built, so what is cancelled below is running
! "$r" call --cancel-after 3000 "$a" "$address" "$id_b" "$held" held 50000 1 2>"$work/call6.log"
grep -q Cancelled "$work/call6.log"
"$r" call "$a" "$address" "$id_b" "$held" held 50000 1 >"$work/call8.log" 2>&1 & caller=$!
until_true() { for _ in $(seq 200); do ! "$@" || return 0; sleep 0.1; done; echo "still not so after 20 s: $*"; cat "$work/serve.log"; tail -n 3 "$work"/call[678].log; jobs; exit 1; }
running() { pgrep -f "$b/cache/.*/app" >/dev/null; }
until_true running; kill $caller; wait $caller 2>/dev/null || true
wait $serving
[[ $(grep -c 'says "outer released"' "$work/serve.log") -eq 3 && $(grep -c 'cached, Cancelled' "$work/serve.log") -eq 2 ]] || { cat "$work/serve.log"; exit 1; }
# A receiver killed outright: its program ends by itself.
"$r" serve "$b" 127.0.0.1:0 "$kit" 2>>"$work/serve.log" & killed=$!
listening() { [[ $(grep -c '^receiving on' "$work/serve.log") -eq 2 ]]; }
until_true listening; address=$(cat "$b/address")
"$r" call --within 60000 "$a" "$address" "$id_b" "$held" held 50000 1 >/dev/null 2>&1 & caller=$!
gone() { ! running; }
until_true running
kill -9 $killed; kill $caller; wait $killed $caller 2>/dev/null || true
until_true gone # the program itself would have slept for 50 s
grep -q '3 objects sent' "$work/call1.log" && grep -q '0 objects sent' "$work/call2.log"
sed 's/^/caller: /' "$work/call1.log" "$work/call2.log"
sed 's/^/receiver: /' "$work/serve.log"
grep -q '3 objects fetched, built, 84' "$work/serve.log" && grep -q '0 objects fetched, cached, 400' "$work/serve.log"
echo "command: twice 21 = 84 cold over TCP, twice 100 = 400 from the cache"
echo "command: a granted file adds up to 294; after revoke the same call is refused"
echo "command: a cancelled call and one whose caller was killed each release what they held once; a killed receiver leaves no program"

# What ran beside all that: the library checks, the fiber checks, and the three wrong receivers.
wait $main || { cat "$work/main.log"; exit 1; }
cat "$work/main.log"
wait $fibers || { cat "$work/fibers.log"; exit 1; }
cat "$work/fibers.log"
for v in forgets-children kills-at-once always-clean; do
  ! wait "${wrongs[0]}" || { echo "wrong receiver $v not noticed"; exit 1; }
  wrongs=("${wrongs[@]:1}")
  echo "wrong receiver $v noticed: $(grep -A1 panicked "$work/wrong/$v.log" | grep -o 'fibers.rs:[0-9]*' | head -1) after $(grep -c '^[a-z-]*: ' "$work/wrong/$v.log") good lines"
done
