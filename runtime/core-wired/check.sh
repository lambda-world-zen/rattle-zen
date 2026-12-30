#!/usr/bin/env bash
# The trusted core reached from Gaucho source, through the real gaucho command of a throwaway compiler patched with
# ../lang.patch, on an Apple silicon Mac.
#   check.sh [KIT]    KIT is an installed Rattle Mac kit; it is copied, not changed
set -euo pipefail
[[ $(uname -sm) == "Darwin arm64" ]] || { echo 'needs an Apple silicon Mac' >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../.." && pwd)
export LC_ALL=C
kit=${1:-$(eval echo "~$(id -un)")/Library/Caches/rattle-zen/mac-v2}
[[ -x $kit/rattle-mac ]] || { echo "no Rattle kit at $kit" >&2; exit 2; }
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/core-wired.XXXXXX")" && pwd -P)
trap 'chmod -R u+rwX "$work"; rm -rf "$work"' EXIT
mkdir -p "$work/tools" "$work/gaucho"; cp -R "$root/lang" "$work/lang"; cp -R "$root/tools/gaucho-std-runtime" "$work/tools/"
cp -R "$root/gaucho/runtime" "$work/gaucho/runtime"
patch -s -d "$work" -p1 < "$here/../lang.patch"
mkdir "$work/kit"; (cd "$kit"; for f in *; do case $f in gaucho-*) ;; *) cp -Rc "$f" "$work/kit/" 2>/dev/null || cp -R "$f" "$work/kit/";; esac; done)
export GAUCHO_HOME=$work/kit
cd "$work"
mine=$work/gaucho/runtime/core-wired
bad=0
fail() { echo "FAIL $*"; bad=1; }

[[ $(lang/gaucho run "$root/lang/examples/hello.gh" 2> build.log | tail -1) = 42 ]] || { tail -30 build.log; echo 'the patched compiler, or hello'; exit 1; }
echo 'hello still prints 42'

if lang/gaucho build "$mine/tour.gh" -o tour > tour.log 2>&1; then
  ./tour > tour.out 2>&1 || fail 'the tour stopped'
  diff "$here/expected" tour.out > tour.diff && echo "tour: $(wc -l < "$here/expected" | tr -d ' ') lines exact" || { fail 'tour'; cat tour.diff; }
  grep -q 'pub mod zcore' <(lang/gaucho emit "$mine/tour.gh") || fail 'the tour does not carry the core'
else fail 'the tour does not build'; tail -30 tour.log; lang/gaucho emit "$mine/tour.gh" > tour.rt 2>&1 || true; grep -n 'zcore::' tour.rt | head -5; fi
! grep -q 'zcore' <(lang/gaucho emit "$root/lang/examples/concurrent.gh") || fail 'a program without the core carries it'

# The same program outside gaucho/runtime is refused at its first use of the core.
mkdir elsewhere; cp "$mine/tour.gh" elsewhere/
if lang/gaucho build elsewhere/tour.gh -o no-tour > out.log 2>&1; then fail 'the tour was accepted outside the runtime'
else echo "outside the runtime: $(grep -m1 'trusted core' out.log || tail -1 out.log)"; fi

for f in "$mine"/refused/*.gh; do
  name=$(basename "$f" .gh); want=$(sed -n '1s/^-- refused: //p' "$f")
  if lang/gaucho build "$f" -o "no-$name" > "no-$name.log" 2>&1; then fail "$name was accepted"; continue; fi
  got=$(tail -1 "no-$name.log"); got=${got#"$f":}
  if [[ $got = "$want" && ! -e no-$name ]]; then echo "refused $name: $got"; else fail "$name: want [$want], said [$got]"; fi
done
[[ $bad = 0 ]] && echo 'all as expected'
exit $bad
