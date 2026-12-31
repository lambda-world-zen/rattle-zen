#!/usr/bin/env bash
# lang/std/integers/check.sh [KIT]: the fixed-width numbers against tools/gaucho-basics/expected.txt.
#   native   integers.rt, built by Rattle, prints every number line exactly. The program is given only the left
#            side of each line. Six wrong versions of the module must each print something else.
#   library  integers.gh passes native Gaucho's checker with stand-ins for the types and primitives the compiler
#            does not have yet, and three misuses are refused.
# On an Apple silicon Mac, KIT is the Rattle kit (default: lang/gaucho's). On x86 Linux only the native part runs.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../.." && pwd)
work=$(mktemp -d "${ZEN_SCRATCH:-${TMPDIR:-/tmp}}/integers.XXXXXX"); work=$(cd "$work" && pwd -P)
trap 'rm -rf "$work"' EXIT
mac=; [[ $(uname -sm) == "Darwin arm64" ]] && mac=1
kit=${1:-${GAUCHO_HOME:-$HOME/Library/Caches/rattle-zen/mac-v2}}; [[ $mac ]] || kit=${1:-/mnt/data/zen-rattle/x86/rattle-x86_64-linux}

# The program: one call per number line of expected.txt, made from what stands left of the equals sign.
grep -E '^(add|sub|mul|wrapAdd|wrapSub|wrapMul|div|rem|and|or|xor|shl|shr|convert) ' "$root/tools/gaucho-basics/expected.txt" > "$work/want"
sed 's/ = .*//' "$work/want" | awk '
  BEGIN { split("add checked_add sub checked_sub mul checked_mul wrapAdd wrapping_add wrapSub wrapping_sub wrapMul wrapping_mul div divide rem remainder and bit_and or bit_or xor bit_xor shl shift_left shr shift_right", n, " ")
          for (i = 1; i in n; i += 2) f[n[i]] = n[i + 1]
          print "fn answer<T: Fixed>(r: Result<T, NumberError>) -> String { match r { Ok(v) => format!(\"Ok {}\", T::show_fixed(v)), Err(e) => format!(\"Err {:?}\", e) } }" }
  { if ($1 == "convert") call = "answer(convert::<" tolower($2) ", " tolower($3) ">(" $4 "))"
    else { call = "<" tolower($2) " as Fixed>::" f[$1] "(" $3 ", " $4 ")"
           call = ($1 ~ /^(wrap|and|or|xor)/) ? "<" tolower($2) " as Fixed>::show_fixed(" call ")" : "answer(" call ")" }
    body[int(NR / 50)] = body[int(NR / 50)] "    println!(\"" $0 " = {}\", " call ");\n" }
  END { for (i = 0; i in body; i++) print "fn part" i "() {\n" body[i] "}"
        print "fn main() {"; for (i = 0; i in body; i++) print "    part" i "();"; print "}" }' > "$work/program"
build() { # SOURCE OUTPUT
  if [[ $mac ]]; then "$kit/rattle-mac" --app "$1" -o "$2"; return; fi
  local libs=() deps= c
  for c in core os access global alloc heap std; do libs+=("$c=library/$c/src/lib.rt$deps"); deps="$deps,$c"; done
  (cd "$kit" && TMPDIR="$work" ./rattle build --unproved -O3 --crate-name numbers --output "$2" \
    --library-crates core,os,access,global,alloc,heap,std "${libs[@]}" "numbers=$1,core,std")
}
native() { # NAME SED: prints how many lines differ, or why it did not build
  mkdir "$work/$1"
  sed -e "$2" "$here/integers.rt" > "$work/$1/module"
  [[ $1 == right ]] || ! cmp -s "$here/integers.rt" "$work/$1/module" || { echo "changed nothing"; return; }
  cat "$work/$1/module" "$work/program" > "$work/$1/main.rt"
  build "$work/$1/main.rt" "$work/$1/app" > "$work/$1/log" 2>&1 || { echo "did not build"; head -30 "$work/$1/log"; return; }
  env -i "$work/$1/app" > "$work/$1/got" || { echo "stopped"; return; }
  diff "$work/want" "$work/$1/got" > "$work/$1/diff"; grep -c '^<' "$work/$1/diff"
}

library() {
  local g=$work/library; mkdir "$g"
  { cat "$here/integers.gh"
    for t in U8 U32 U64 I64; do echo "data $t = ${t}Of Nat"; done
    # Every primitive an instance uses, with the type its class method has there.
    awk '/^class /{c=1; next} /^instance /{c=0; t=$3; next}
         c && / : /{k=$1; s=$0; sub(/^[^:]*: /, "", s); sig[k]=s}
         !c && t && / = /{p=$0; sub(/.* = /, "", p); split(p, w, " "); s=" " sig[$1] " "; gsub(/ n /, " " t " ", s); gsub(/ n /, " " t " ", s)
           r=s; sub(/.*-> /, "", r); r=r ""; v = r ~ /^Result/ ? "Err OutOfRange" : r ~ /^Bool/ ? "0 < 1" : r ~ /^Text/ ? "\"" t "\"" : "a"
           print w[1] " :" s; a=$0; sub(/ =.*/, "", a); sub(/^ *[^ ]*/, "", a); print w[1] a " = " v }' "$here/integers.gh"
    cat "$here/example.gh"; } > "$g/right.gh"
  { cat "$g/right.gh"; printf 'mixed : U8 -> U32 -> U8\nmixed a b = wrappingAdd a b\n'; } > "$g/mixed.gh"
  { cat "$g/right.gh"; printf 'ignored : U8 -> U8\nignored a = checkedAdd a a\n'; } > "$g/ignored.gh"
  { cat "$g/right.gh"; printf 'plain : U8 -> Nat\nplain a = a + 1\n'; } > "$g/plain.gh"
  bash "$root/lang/gaucho" run "$g/right.gh" > "$g/right" 2> "$g/right.log"  # first: it builds the native Gaucho the others share
  if cmp -s "$here/example.out" "$g/right"; then echo "library: checks, lowers and runs with stand-ins"; else echo "library FAILED"; head -20 "$g/right"; tail -c 1500 "$g/right.log"; echo; fi
  local c
  for c in mixed ignored plain; do { bash "$root/lang/gaucho" check "$g/$c.gh" > "$g/$c" 2>&1 && echo ACCEPTED > "$g/$c"; } & done; wait
  for c in mixed:'U32' ignored:'Result' plain:'Nat'; do
    said=$(sed 's/^.*\.gh:[0-9]*: //' "$g/${c%%:*}" | head -1)
    case $said in ACCEPTED|*"refused this program"*) echo "misuse ${c%%:*} FAILED: $said" ;; *"${c#*:}"*) echo "misuse ${c%%:*}: refused, $said" ;; *) echo "misuse ${c%%:*} FAILED: $said" ;; esac
  done
}

# The two halves run side by side. Both need the kit, so it is installed first.
if [[ $mac ]]; then
  export GAUCHO_HOME=$kit
  [[ -d $kit ]] || { mkdir -p "$(dirname "$kit")" && mkdir "$work/home" && env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin HOME="$work/home" TMPDIR="$work/home" LC_ALL=C bash "$root/lang/compiler/install-mac-v2.sh" "$kit" > "$work/kit.log" 2>&1; } || { tail -20 "$work/kit.log"; exit 1; }
  library > "$work/library.said" & half=$!
fi
native right '' > "$work/right.said" &
native wraps 's/a.checked_add(b).ok_or(NumberError::Overflow)/Ok(a.wrapping_add(b))/' > "$work/wraps.said" &
native width 's/if amount >= Self::WIDTH/if amount > 64/' > "$work/width.said" &
wait $(jobs -p | grep -vx "${half:-none}")
native cut 's/if wide < .*$/if false { return Err(NumberError::OutOfRange); }/' > "$work/cut.said" &
native smallest 's/a.checked_div(b).ok_or(NumberError::Overflow)/Ok(a.wrapping_div(b))/' > "$work/smallest.said" &
native sign 's/Ok(a >> (amount as u32))/Ok(((a as u64) >> (amount as u32)) as $T)/' > "$work/sign.said" &
native floor 's/Ok(a.wrapping_rem(b))/Ok(if a.wrapping_rem(b) != 0 \&\& (a < 0) != (b < 0) { a.wrapping_rem(b).wrapping_add(b) } else { a.wrapping_rem(b) })/' > "$work/floor.said" &
wait
cat "$work/library.said" 2>/dev/null
bad=0
if [[ $(cat "$work/right.said") == 0 ]]; then echo "native: $(wc -l < "$work/want" | tr -d ' ') lines exact"; else echo "native FAILED: $(cat "$work/right.said")"; head -20 "$work/right/diff" 2>/dev/null; bad=1; fi
for w in wraps width cut smallest sign floor; do
  n=$(cat "$work/$w.said")
  if [[ $n =~ ^[1-9][0-9]*$ ]]; then echo "wrong version $w: noticed on $n lines"; else echo "wrong version $w FAILED: $n"; bad=1; fi
done
grep -q FAILED "$work/library.said" 2>/dev/null && bad=1
(( bad )) || echo "all as expected"
exit $bad
