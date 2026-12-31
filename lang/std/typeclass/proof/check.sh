#!/bin/bash
# Proves the laws of Rattle Zen's standard type classes with Rattle's own prover, of the instances as written in
# lang/std/typeclass/prelude.rz, and shows that instances which type-check but break a law are refused.
#   sudo -n lang/std/typeclass/proof/check.sh [KIT SOURCE BASE WORK]
# KIT holds `rattle`. SOURCE has github.com/anthropics/rattle's antt/ and rattle/ folders at the kit's revision.
# BASE is the work folder of core-rattle/prove.sh after its `logic` and `core` steps. WORK is written to, in a new
# folder each time. The defaults are this machine's.
set -uo pipefail
kit=${1:-${RATTLE_X86_KIT:?set RATTLE_X86_KIT to the official x86-64 Linux Rattle kit}} source=${2:-${RATTLE_PROVE:?set RATTLE_PROVE to the Rattle prover checkout}}
base=${3:-$source/work} work=${4:-$(mktemp -d -t typeclass-laws.XXXXXX)}
here=$(realpath "$(dirname "$0")"); repo=$(realpath "$here/../../../.."); export LC_ALL=C
prelude=$repo/lang/std/typeclass/prelude.rz
for it in "$kit/rattle" "$base/logic.done" "$base/core.done" "$base/hashes"; do
  [ -e "$it" ] || { echo "missing: $it (core-rattle/prove.sh KIT SOURCE BASE logic, then core)"; exit 2; }
done
mkdir -p "$work" && work=$(mktemp -d "$work/$(date +%Y%m%d-%H%M%S)-XXXX") || exit 2
echo "compiler $(sha256sum < "$kit/rattle" | cut -c1-16), work in $work"

eval "$(sed -n '/^libraries=(/,/)$/p' "$repo/core-rattle/prove.sh")"
logic=()
for it in "${libraries[@]}"; do
  folder=${it#*=}; [[ $folder = antt/* ]] || folder=rattle/logic/$folder
  logic+=(--logic "${it%%=*}=$source/$folder/src")
done
r() {
  local step=$1; shift
  "$kit/rattle" "$step" --crate-name typeclass_laws --threads 2 --logic-hashes "$base/hashes" "${logic[@]}" \
    --checked-logic "$base/logic" --contracts "$base/core.contracts" "$@"
}
named() { (cd "$3" && find "$2" -name '*.antt' | sort) | while read -r f; do echo "$1"; echo "${f#"$2"/}=$3/$f"; done; }
prove() { # <crate folder> <output, without its extension>
  "$kit/rattle" interface --crate-name typeclass_laws --interface "$base/core.rti" --codegen-interface "$base/core.rtc" \
    --output "$2.rti" --codegen-output "$2.rtc" "$1/src/lib.rt" || return 1
  local files; mapfile -t files < <(named --spec specs "$1"; named --antt proofs "$1")
  r theorem --untracked --interface "$base/core.rti" "${files[@]}" --output "$2.theorem" "$1/src/lib.rt"
}

bad=0
if grep -rnE 'Prim\.Axiom|unproved' "$here"/{src,specs,proofs}; then echo "FAIL  an axiom or a gap"; bad=1; fi
# The model must be the one the compiler writes from today's source, never a hand-edited copy.
model=$work/native-laws
bash "$here/build-model.sh" "$model" || exit 2
"$model" "$prelude" > "$work/generated.antt" || exit 2
if diff -u "$here/specs/Lib.antt" "$work/generated.antt" > "$work/model.diff"; then
  echo "pass  specs/Lib.antt is what the compiler writes from prelude.rz"
else echo "FAIL  specs/Lib.antt differs from the native Gaucho model"; cat "$work/model.diff"; bad=1; fi
if prove "$here" "$work/laws" > "$work/laws.log" 2>&1 && [ -s "$work/laws.theorem" ]; then
  echo "pass  proved: every law in proofs/Laws.antt, for Option, Result e and Effect e"
else echo "FAIL  the laws"; cat "$work/laws.log"; exit 1; fi
if r typing --output "$work/laws.typing" "$work/laws.theorem" > "$work/typing.log" 2>&1 && [ -s "$work/laws.typing" ]; then
  echo "pass  type checked: the theorem's MIR"
else echo "FAIL  the typing step"; head -20 "$work/typing.log"; bad=1; fi

# The laws as approved. A weaker law proves as easily as a strong one, so any change to a statement stops here.
guarantees() { awk '/^pub [a-z_]+ :/{on=1} on&&/^[a-z_]+ .*=/{on=0} on' "$1"/proofs/Laws.antt; }
if diff -u "$here/approved/guarantees.txt" <(guarantees "$here") > "$work/guarantees.diff"; then
  echo "pass  the laws are the approved ones (approved/guarantees.txt)"
else echo "FAIL  a law differs from the approved one"; cat "$work/guarantees.diff"; bad=1; fi

# A false instance: the .rz source changed, type-checked and turned into a model again; the prover must refuse it.
refused() { # <name> <sed expression on prelude.rz> <the law it breaks>
  local copy; copy=$work/false-$((++count)); mkdir "$copy" && cp -R "$here"/{src,specs,proofs} "$copy/" || exit 2
  sed "$2" "$prelude" > "$copy/prelude.rz"
  if cmp -s "$prelude" "$copy/prelude.rz"; then echo "FAIL  $1: the control changed nothing"; bad=1; return; fi
  if ! "$model" "$copy/prelude.rz" > "$copy/specs/Lib.antt" 2> "$copy/model.log"; then
    echo "FAIL  $1: the type checker refused it, so it does not test the prover"; cat "$copy/model.log"; bad=1; return
  fi
  if prove "$copy" "$copy/out" > "$copy/log" 2>&1 || [ -e "$copy/out.theorem" ]; then echo "FAIL  $1: accepted"; bad=1
  elif grep -q "$3" "$copy/log"; then echo "pass  refused: $1"
  else echo "FAIL  $1: refused for another reason"; head -20 "$copy/log"; bad=1; fi
}
count=0
refused "an Option map that forgets the value" 's/^    | Some a -> Some (g a)$/    | Some a -> None/' 'option_map_id'
refused "an Option bind that never calls its function" 's/^    | Some a -> k a$/    | Some a -> None/' 'option_left_id'
refused "a Result recover that ignores its handler" 's/^    | Err e -> h e$/    | Err e -> Err e/' 'result_recover_raise'
refused "an Effect ap that runs the argument before the function" \
  's/^  ap mg x = Suspend (\\u -> match run mg with | Err e -> Err e | Ok g -> map g (run x))$/  ap mg x = Suspend (\\u -> match run x with | Err e -> Err e | Ok a -> map (\\g -> g a) (run mg))/' 'effect_ap_order\|Effect_ap_case1'
[ $bad = 0 ] && echo "all as expected"
exit $bad
