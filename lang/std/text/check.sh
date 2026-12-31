#!/usr/bin/env bash
# lang/std/text/check.sh [KIT]: Gaucho's bytes and text against tools/gaucho-basics/expected.txt and cases.txt.
#   native   text.rt, built by Rattle, prints every utf8, at, slice and compare line of expected.txt and every line
#            of cases.txt exactly, given only their left sides. Seven wrong versions must each print something else.
#   library  text.gh, with stand-ins for Bytes, U8 and the primitives the compiler does not have yet, passes native
#            Gaucho's checker, example.gh runs over it and prints example.out exactly, and three misuses are refused
#            (Apple silicon only).
# KIT is the Rattle kit (default: lang/gaucho's on a Mac, the x86 kit on Linux).
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../.." && pwd)
work=$(mktemp -d "${ZEN_SCRATCH:-${TMPDIR:-/tmp}}/text.XXXXXX"); work=$(cd "$work" && pwd -P)
trap 'rm -rf "$work"' EXIT
mac=; [[ $(uname -sm) == "Darwin arm64" ]] && mac=1
kit=${1:-${GAUCHO_HOME:-$HOME/Library/Caches/rattle-zen/mac-v2}}; [[ $mac ]] || kit=${1:-/mnt/data/zen-rattle/x86/rattle-x86_64-linux}

{ grep -E '^(utf8|at|slice|compare) ' "$root/tools/gaucho-basics/expected.txt"; cat "$here/cases.txt"; } > "$work/want"
# The program: one call per line, made from what stands left of the equals sign.
sed 's/ = .*//' "$work/want" | awk '
  function bytes(x,   s, i) { s = "&[0u8; 0][..]"; if (length(x) > 1) { s = "&["; for (i = 2; i < length(x); i += 2) s = s (i > 2 ? ", " : "") "0x" substr(x, i, 2) "u8"; s = s "][..]" } return s }
  function points(x,   n, p, i, s) { n = split(x, p, ","); s = "&["; for (i = 1; i <= n; i++) s = s (i > 1 ? ", " : "") "0x" p[i] "u32"; return s "][..]" }
  function text(x) { return "text_from_bytes(" bytes(x) ").unwrap()" }
  { if ($1 == "utf8") c = "show_points(utf8_decode(" bytes($2) "))"
    else if ($1 == "at") c = "show_at(bytes_at(" bytes($2) ", " $3 "))"
    else if ($1 == "slice") c = "show_some(bytes_slice(" bytes($2) ", " $3 ", " $4 "))"
    else if ($1 == "compare") c = "show_order(bytes_compare(" bytes($2) ", " bytes($3) "))"
    else if ($1 == "encode") c = "show_bytes(utf8_encode(" points($2) "))"
    else if ($1 == "roundtrip") c = "show_bytes(utf8_encode(&utf8_decode(" bytes($2) ").unwrap()))"
    else if ($1 == "text") c = "show_text(text_from_bytes(" bytes($2) "))"
    else if ($1 == "textLength") c = "length_of(" text($2) ")"
    else if ($1 == "textSlice") c = "slice_of(" text($2) ", " $3 ", " $4 ")"
    else if ($1 == "textCompare") c = "compare_of(" text($2) ", " text($3) ")"
    else if ($1 == "concat") c = "hex(&bytes_concat(" bytes($2) ", " bytes($3) "))"
    else if ($1 == "length") c = "format!(\"{}\", bytes_length(" bytes($2) "))"
    else { print "unknown case " $1 > "/dev/stderr"; exit 1 }
    body[int(NR / 40)] = body[int(NR / 40)] "    println!(\"" $0 " = {}\", " c ");\n" }
  END { for (i = 0; i in body; i++) print "fn part" i "() {\n" body[i] "}"
        print "fn main() {"; for (i = 0; i in body; i++) print "    part" i "();"; print "}" }' > "$work/calls" || exit 1
cat > "$work/show" <<'RT'
fn digits(n: u64, base: u64) -> String {
    let d = b"0123456789abcdef"; let mut v = Vec::new(); let mut n = n;
    loop { v.push(d[(n % base) as usize]); n /= base; if n == 0 { break; } }
    v.reverse(); String::from_utf8(v).unwrap()
}
fn hex(b: &[u8]) -> String {
    let mut s = String::from("x");
    for c in b { if *c < 16 { s.push('0'); } s.push_str(&digits(*c as u64, 16)); }
    s
}
fn show_error(e: TextError) -> String {
    match e { TextError::InvalidUtf8(n) => format!("Err InvalidUtf8 {}", n), TextError::InvalidCodePoint(n) => format!("Err InvalidCodePoint {}", n) }
}
fn show_points(r: Result<Vec<u32>, TextError>) -> String {
    match r {
        Ok(v) => { let mut s = String::from("Ok ["); let mut i = 0; while i < v.len() { if i > 0 { s.push(','); } s.push_str(&digits(v[i] as u64, 16)); i += 1; } s.push(']'); s }
        Err(e) => show_error(e),
    }
}
fn show_bytes(r: Result<Vec<u8>, TextError>) -> String { match r { Ok(b) => format!("Ok {}", hex(&b)), Err(e) => show_error(e) } }
fn show_at(o: Option<u8>) -> String { match o { Some(b) => format!("Some {}", b), None => String::from("None") } }
fn show_some(o: Option<Vec<u8>>) -> String { match o { Some(b) => format!("Some {}", hex(&b)), None => String::from("None") } }
// Rattle's own language lets no Text be dropped, so each helper gives its texts back as bytes when done.
fn show_text(r: Result<Text, TextError>) -> String { match r { Ok(t) => format!("Ok {}", hex(&text_into_bytes(t))), Err(e) => show_error(e) } }
fn length_of(t: Text) -> String { let n = text_length(&t); let _b = text_into_bytes(t); format!("{}", n) }
fn slice_of(t: Text, from: u64, to: u64) -> String {
    let s = match text_slice(&t, from, to) { Some(p) => format!("Some {}", hex(&text_into_bytes(p))), None => String::from("None") };
    let _b = text_into_bytes(t); s
}
fn compare_of(a: Text, b: Text) -> String { let o = text_compare(&a, &b); let _x = text_into_bytes(a); let _y = text_into_bytes(b); show_order(o) }
fn show_order(o: Order) -> String { match o { Order::Less => String::from("Less"), Order::Equal => String::from("Equal"), Order::Greater => String::from("Greater") } }
RT
build() { # SOURCE OUTPUT
  if [[ $mac ]]; then "$kit/rattle-mac" --app "$1" -o "$2"; return; fi
  local libs=() deps= c
  for c in core os access global alloc heap std; do libs+=("$c=library/$c/src/lib.rt$deps"); deps="$deps,$c"; done
  (cd "$kit" && TMPDIR="$work" ./rattle build --unproved -O3 --crate-name text --output "$2" \
    --library-crates core,os,access,global,alloc,heap,std "${libs[@]}" "text=$1,core,std")
}
native() { # NAME SED: prints how many lines differ, or why it did not build
  mkdir "$work/$1"
  sed -e "$2" "$here/text.rt" > "$work/$1/module"
  [[ $1 == right ]] || ! cmp -s "$here/text.rt" "$work/$1/module" || { echo "changed nothing"; return; }
  cat "$work/$1/module" "$work/show" "$work/calls" > "$work/$1/main.rt"
  build "$work/$1/main.rt" "$work/$1/app" > "$work/$1/log" 2>&1 || { echo "did not build"; head -30 "$work/$1/log"; return; }
  env -i "$work/$1/app" > "$work/$1/got" || { echo "stopped"; return; }
  diff "$work/want" "$work/$1/got" > "$work/$1/diff"; grep -c '^<' "$work/$1/diff"
}

library() {
  local g=$work/library; mkdir "$g"
  { cat "$here/text.gh"
    cat <<'GH'
data Bytes = BytesOf Nat
data U8 = U8Of Nat
bytesLength : Bytes -> Nat
bytesLength b = 0
bytesAt : Bytes -> Nat -> Option U8
bytesAt b i = None
bytesSlice : Bytes -> Nat -> Nat -> Option Bytes
bytesSlice b f t = None
bytesConcat : Bytes -> Bytes -> Bytes
bytesConcat a b = a
bytesCompare : Bytes -> Bytes -> Order
bytesCompare a b = Equal
textFromBytes : Bytes -> Result TextError Text
textFromBytes b = Err (InvalidUtf8 0)
textBytes : Text -> Bytes
textBytes t = BytesOf 0
textLength : Text -> Nat
textLength t = 0
textByteLength : Text -> Nat
textByteLength t = 0
textSlice : Text -> Nat -> Nat -> Option Text
textSlice t f e = None
textConcat : Text -> Text -> Text
textConcat a b = a ++ b
textCompare : Text -> Text -> Order
textCompare a b = Equal
GH
    cat "$here/example.gh"; } > "$g/right.gh"
  { cat "$g/right.gh"; printf 'bad : Bytes -> Text\nbad b = b\n'; } > "$g/bytes.gh"
  { cat "$g/right.gh"; printf 'ignored : Bytes -> Text\nignored b = textFromBytes b\n'; } > "$g/ignored.gh"
  { cat "$g/right.gh"; printf 'unchecked : Bytes -> U8\nunchecked b = bytesAt b 0\n'; } > "$g/unchecked.gh"
  # First: it installs the kit the others share.
  if bash "$root/lang/gaucho" check "$g/right.gh" > "$g/right" 2> "$g/right.log"; then echo "library: checks with stand-ins"; else echo "library FAILED"; cat "$g/right"; tail -c 1500 "$g/right.log"; echo; fi
  bash "$root/lang/gaucho" run "$g/right.gh" > "$g/ran" 2> "$g/ran.log"; local code=$?
  if (( code == 0 )) && cmp -s "$here/example.out" "$g/ran"; then echo "library: example runs, $(wc -l < "$here/example.out" | tr -d ' ') lines exact"
  else echo "library run FAILED (exit $code)"; diff "$here/example.out" "$g/ran" | head -20; tail -c 1500 "$g/ran.log"; echo; fi
  local c said
  for c in bytes:'Bytes' ignored:'Result' unchecked:'Option'; do
    if bash "$root/lang/gaucho" check "$g/${c%%:*}.gh" > "$g/${c%%:*}" 2>&1; then echo "misuse ${c%%:*} FAILED: accepted"; continue; fi
    said=$(sed 's/^.*\.gh:[0-9]*: //' "$g/${c%%:*}" | head -1)
    case $said in *"refused this program"*) echo "misuse ${c%%:*} FAILED: $said" ;; *"${c#*:}"*) echo "misuse ${c%%:*}: refused, $said" ;; *) echo "misuse ${c%%:*} FAILED: $said" ;; esac
  done
}

if [[ $mac ]]; then library > "$work/library.said"; cat "$work/library.said"; fi
native right '' > "$work/right.said" &
native overlong 's/if cp < least { return Err(TextError::InvalidUtf8(i as u64)); }//' > "$work/overlong.said" &
native surrogate 's/if cp >= 0xd800 [&][&] cp <= 0xdfff { return Err(TextError::InvalidUtf8(i as u64)); }//' > "$work/surrogate.said" &
native offset 's/if c [&] 0xc0 != 0x80 { return Err(TextError::InvalidUtf8(i as u64)); }/if c \& 0xc0 != 0x80 { return Err(TextError::InvalidUtf8((i + k) as u64)); }/' > "$work/offset.said" &
wait
native shortened 's/if from > to || to > b.len() as u64 { return None; }/let to = if to > b.len() as u64 { b.len() as u64 } else { to }; if from > to { return None; }/' > "$work/shortened.said" &
native length 's/^    let mut i = 0;$/    if a.len() != b.len() { return if a.len() < b.len() { Order::Less } else { Order::Greater }; } let mut i = 0;/' > "$work/length.said" &
native boundary 's/if !boundary(.*{ return None; }//' > "$work/boundary.said" &
native encode 's/if (c >= 0xd800 [&][&] c <= 0xdfff) || c > 0x10ffff/if c > 0x10ffff/' > "$work/encode.said" &
wait
bad=0
if [[ $(cat "$work/right.said") == 0 ]]; then echo "native: $(wc -l < "$work/want" | tr -d ' ') lines exact"; else echo "native FAILED: $(cat "$work/right.said")"; head -20 "$work/right/diff" 2>/dev/null; bad=1; fi
for w in overlong surrogate offset shortened length boundary encode; do
  n=$(cat "$work/$w.said")
  if [[ $n =~ ^[1-9][0-9]*$ ]]; then echo "wrong version $w: noticed on $n lines"; else echo "wrong version $w FAILED: $n"; bad=1; fi
done
grep -q FAILED "$work/library.said" 2>/dev/null && bad=1
(( bad )) || echo "all as expected"
exit $bad
