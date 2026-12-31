#!/bin/bash
# Git objects read in Gaucho through the Files grant alone, beside the seed's own reader, on an ARM64 Mac, no Rust:
#   bash gaucho/store/check/git.sh SEED_RELEASE_DIRECTORY
# The seed has no byte reads, so the compiler in gaucho/, built by it, builds the reader, in a disposable copy with the
# driver of tools/gaucho-arm64-whole. First parts.gh reads parts of files; two grants made wrong must be noticed.
# The repositories and the answers are saved. Four readers made wrong must be noticed.
set -euo pipefail
[[ $# == 1 ]] || { echo 'usage: git.sh SEED_RELEASE_DIRECTORY' >&2; exit 2; }
root=$(cd "$(dirname "$0")/../../.." && pwd -P); here=$root/gaucho/store/check; seed=$1; export LC_ALL=C
work=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/git.XXXXXX")" && pwd -P); trap 'rm -rf "$work"' EXIT
mkdir "$work/copy"
(cd "$root" && tar cf - gaucho tools/gaucho-arm64-std tools/gaucho-arm64-whole) | tar xf - -C "$work/copy"
touch "$work/copy/.disposable"; bash "$work/copy/tools/gaucho-arm64-whole/lay.sh" "$work/copy"
bash "$root/seed/build.sh" "$seed" "$work/copy/gaucho/compiler/main.gh" "$work/one" > "$work/log" 2>&1 || { grep -v ^note: "$work/log" | head -c 3000; exit 1; }
# The repositories, the rows to ask and what the seed's own reader answered, saved once (tools/gaucho-rust-answers/save.sh).
mkdir "$work/saved"; xz -dc "$root/tools/gaucho-rust-answers/gitread.tar.xz" | tar -xpf - -C "$work/saved"; mv "$work/saved/in" "$work/in"
rows=$(wc -l < "$work/in/plan" | tr -d ' '); [[ $rows -gt 0 && $(ls "$work/saved/want" | wc -l | tr -d ' ') == "$rows" ]] || { echo 'FAIL the saved answers do not fit the rows'; exit 1; }
# Beside those answers, word for word. Where the seed's reader stopped, any refusal in words is right.
compared() { # OUT [quiet]
  local i=0 differ=0 ok=0 refused=0 want
  while [[ $i -lt $rows ]]; do
    want=$work/saved/want/$i
    if [[ -f $1/$i ]] && { cmp -s "$want" "$1/$i" || { [[ $(head -c 8 "$want") == stopped ]] && [[ $(head -c 8 "$1/$i") == 'refused ' ]]; }; }; then
      if [[ $(head -c 2 "$1/$i") == ok ]]; then ok=$((ok + 1)); else refused=$((refused + 1)); fi
    else differ=$((differ + 1)); [[ -n ${2:-} || $differ -gt 12 ]] || { echo "DIFFERS row $i: $(sed -n "$((i + 1))p" "$work/in/plan" | cut -c1-200)"; head -c 200 "$want"; echo; [[ ! -f $1/$i ]] || head -c 200 "$1/$i"; echo; }; fi
    i=$((i + 1))
  done
  [[ -n ${2:-} ]] || echo "$ok answers and $refused refusals the same"
  if [[ -n ${2:-} ]]; then echo "$differ differ"; else echo "$rows rows, $differ differ"; [[ $differ == 0 ]]; fi
}
staged() { # NAME MAIN
  mkdir "$work/$1" "$work/$1/out" "$work/$1/src"; cp -R "$root/gaucho/compiler/syntax" "$root/gaucho/compiler/types" "$root/gaucho/std" "$root/gaucho/store" "$work/$1/src/"; cp "$here/$2" "$work/$1/src/main.gh"
  mkdir "$work/$1/src/library"; cp "$root/gaucho/std"/{prelude,concurrent,host,integers,text}.gh "$work/$1/src/library/"; echo 'object main.gh' > "$work/$1/src/job"
}
build() { # NAME [COPY STAGE_ONE]
  bash "$work/${2:-copy}/gaucho/compiler/macho/build.sh" "$work/${3:-one}" "$work/$1/src" "$work/$1/program" > "$work/$1/log" 2>&1 || { echo "FAIL $1 does not build"; head -c 3000 "$work/$1/log"; return 1; }
}
# A native program gives no memory back yet, so each process takes 20 rows, and three run at once.
split -l 20 -a 2 "$work/in/plan" "$work/share."
share() { # NAME SHARE
  local d=$work/$1/$2; mkdir "$d"; cp "$work/share.$2" "$d/plan"
  /usr/bin/time -l perl -e 'alarm 120; exec @ARGV' "$work/$1/program" "$work/in" "$d" > "$d/said" 2> "$work/$1/cost.$2" || true
  rm "$d/plan" "$d/said"; [[ -z $(ls "$d") ]] || mv "$d"/* "$work/$1/out/"
}
export -f share; export work
cost() { awk '/ real /{t+=$1; c+=$3+$5} /maximum resident/{if ($1>m) m=$1} END{printf "%d s in all, %d s of processor, %d MB at the most in one process\n", t, c, m/1048576}' "$work/$1"/cost.*; }
spoiled() { # NAME FILE FROM TO
  staged "$1" git.gh; sed -i '' "s/$3/$4/" "$work/$1/src/store/$2.gh"
  ! cmp -s "$root/gaucho/store/$2.gh" "$work/$1/src/store/$2.gh" || { echo "FAIL $1: nothing was changed"; return; }
  build "$1" || true
}
noticed() {
  local n; n=$(compared "$work/$1/out" quiet)
  case $n in '0 differ') echo "FAIL $1 was not noticed";; *' differ') [[ -n $(ls "$work/$1/out") ]] && echo "wrong reader noticed: $1, $n" || echo "FAIL $1 did not run";; *) echo "FAIL $1 did not run";; esac
}

lent=$work/lent; mkdir "$lent" "$lent/in"; printf secret > "$work/outside"; : > "$lent/empty"; printf deep > "$lent/in/deep"; ln -s bytes "$lent/link"; ln -s in "$lent/round"
perl -e 'open F, ">:raw", $ARGV[0]; print F map { chr($_ % 256) } 0 .. 999; close F; open G, ">:raw", $ARGV[1]; seek G, 5000000000, 0; print G "z"; close G' "$lent/bytes" "$lent/far"
parts() { printf output > "$work/$1/out/written"; "$work/$1/program" "$lent" "$work/$1/out" > "$work/$1/said" 2>&1 || true; cmp -s "$here/parts.out" "$work/$1/said"; }
wronggrant() { # NAME FROM TO: a native grant made wrong
  cp -R "$work/copy" "$work/$1.copy"; ln "$work/one" "$work/$1.one"; sed -i '' "s/$2/$3/" "$work/$1.copy/gaucho/runtime/host/host.gh"
  ! cmp -s "$work/copy/gaucho/runtime/host/host.gh" "$work/$1.copy/gaucho/runtime/host/host.gh" || { echo "FAIL $1: nothing was changed"; return; }
  staged "$1" parts.gh; build "$1" "$1.copy" "$1.one" || return 0
  parts "$1" && echo "FAIL $1 was not noticed" || echo "wrong grant noticed: $1, $(diff "$here/parts.out" "$work/$1/said" | grep -c '^>') lines"
}
# The first build makes the library and the grants, which the others share.
staged parts parts.gh; build parts || exit 1
parts parts && echo "parts of files: $(grep -c . "$here/parts.out") lines exact" || { echo 'FAIL parts of files'; diff "$here/parts.out" "$work/parts/said" | head -9; }
[[ $("$work/parts/program") == 'not granted' ]] && echo 'nothing lent: not granted' || echo 'FAIL nothing lent'
staged right git.gh
{ build right || true; } > "$work/s1" 2>&1 &
spoiled unhashed repository 'if hash == id then' 'if True then' > "$work/s2" 2>&1 &
spoiled unsummed inflate 'else if adler .* then Ok bytes' 'else if True then Ok bytes' > "$work/s3" 2>&1 &
spoiled shifted repository '(back + 1) \* 128 + c' 'back * 128 + c' > "$work/s4" 2>&1 &
spoiled anytree git 'if has == tree then' 'if True then' > "$work/s5" 2>&1 &
wronggrant followed 'noLink + 4' '4' > "$work/s6" 2>&1 &
wronggrant onepast '(smaller left 1073741824) (from + have)' '(smaller left 1073741824) (from + have + 1)' > "$work/s7" 2>&1 &
wait
for r in right unhashed unsummed shifted anytree; do for s in "$work"/share.*; do echo "$r ${s##*.}"; done; done | xargs -n 2 -P 3 bash -c 'share "$@"' share
{ compared "$work/right/out" || echo FAIL; cost right; } >> "$work/s1"
i=2; for r in unhashed unsummed shifted anytree; do noticed $r >> "$work/s$i"; i=$((i + 1)); done
cat "$work"/s[1-7]
parts parts && ! grep -q FAIL "$work"/s[1-7] && [[ $(cat "$work"/s[2-7] | grep -c '^wrong .* noticed') = 6 ]] && echo 'all as expected'
