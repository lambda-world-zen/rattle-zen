#!/bin/bash
# Proves with Rattle's own prover that the typed core has no null: evaluating a well-typed program gives a value of
# its type, for every program, environment and amount of fuel; no value of any type is null; a value of a data type
# such as Option is one of its constructors with typed fields. Then shows the prover refuses a core that would hand
# out null, and checks with scope.py that the model has every form and primitive the compiler emits.
#   sudo -n lang/compiler/proof/nonull/check.sh [KIT SOURCE BASE WORK]
# KIT holds `rattle`. SOURCE has github.com/anthropics/rattle's antt/ and rattle/ folders at the kit's revision.
# BASE is the work folder of core-rattle/prove.sh after its `logic` and `core` steps. WORK is written to, in a new
# folder each time. The defaults are this machine's. scope.py's JSON line comes before the last.
set -uo pipefail
kit=${1:-/mnt/data/zen-rattle/x86/rattle-x86_64-linux} source=${2:-/mnt/data/zen-rattle/prove}
base=${3:-$source/work} work=${4:-$(mktemp -d -t nonull.XXXXXX)}
here=$(realpath "$(dirname "$0")"); export LC_ALL=C
for it in "$kit/rattle" "$base/logic.done" "$base/core.done" "$base/hashes"; do
  [ -e "$it" ] || { echo "missing: $it (core-rattle/prove.sh KIT SOURCE BASE logic, then core)"; exit 2; }
done
repo=$(realpath "$here/../../../..")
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
  "$kit/rattle" "$step" --crate-name nonull_core --threads 2 --logic-hashes "$base/hashes" "${logic[@]}" \
    --checked-logic "$base/logic" --contracts "$base/core.contracts" "$@"
}
named() { (cd "$3" && find "$2" -name '*.antt' | sort) | while read -r f; do echo "$1"; echo "${f#"$2"/}=$3/$f"; done; }
prove() { # <crate folder> <output, without its extension>
  "$kit/rattle" interface --crate-name nonull_core --interface "$base/core.rti" --codegen-interface "$base/core.rtc" \
    --output "$2.rti" --codegen-output "$2.rtc" "$1/src/lib.rt" || return 1
  local files; mapfile -t files < <(named --spec specs "$1"; named --antt proofs "$1")
  r theorem --untracked --interface "$base/core.rti" "${files[@]}" --output "$2.theorem" "$1/src/lib.rt"
}

bad=0
if grep -rnE 'Prim\.Axiom|unproved|postulate' "$here"/{src,specs,proofs}; then echo "FAIL  an axiom or a gap"; bad=1; fi
if prove "$here" "$work/nonull" > "$work/nonull.log" 2>&1 && [ -s "$work/nonull.theorem" ]; then
  echo "pass  proved: preservation, never-null, option-elim and their lemmas in proofs/Preservation.antt"
else echo "FAIL  the proofs"; cat "$work/nonull.log"; exit 1; fi
if r typing --output "$work/nonull.typing" "$work/nonull.theorem" > "$work/typing.log" 2>&1 && [ -s "$work/nonull.typing" ]; then
  echo "pass  type checked: the theorem's MIR"
else echo "FAIL  the typing step"; head -20 "$work/typing.log"; bad=1; fi

# The statements as approved. A weaker statement proves as easily as a strong one, so any change stops here.
guarantees() { awk '/^ *pub [^ ]+ :/{on=1} on&&/^ *[^ -][^ ]* .*= /&&!/^ *pub /{on=0} on' "$1"/proofs/Preservation.antt; }
if diff -u "$here/approved/guarantees.txt" <(guarantees "$here") > "$work/guarantees.diff"; then
  echo "pass  the statements are the approved ones (approved/guarantees.txt)"
else echo "FAIL  a statement differs from the approved one"; cat "$work/guarantees.diff"; bad=1; fi

# A false core: the line of the proof that must fail is named, so a refusal for any other reason fails here.
# The model changed so that it would hand out null somewhere; the prover must refuse the proofs.
refused() { # <name> <sed expression on specs/Lib.antt> <a word of the clause that must fail>
  local copy; copy=$work/false-$((++count)); mkdir "$copy" && cp -R "$here"/{src,specs,proofs} "$copy/" || exit 2
  sed "$2" "$here/specs/Lib.antt" > "$copy/specs/Lib.antt"
  if cmp -s "$here/specs/Lib.antt" "$copy/specs/Lib.antt"; then echo "FAIL  $1: the control changed nothing"; bad=1; return; fi
  if prove "$copy" "$copy/out" > "$copy/log" 2>&1 || [ -e "$copy/out.theorem" ]; then echo "FAIL  $1: accepted"; bad=1
  elif grep -qF -- "$3" "$copy/log"; then echo "pass  refused: $1"
  else echo "FAIL  $1: refused for another reason"; head -20 "$copy/log"; bad=1; fi
}
count=0
refused "a primitive that returns null (showNat)" 's/^apply showNat vs = nat1 (λ a. vtext a) vs$/apply showNat vs = nat1 (λ a. vnull) vs/' 'apply-ok showNat'
refused "a match that hands its default a null" 's/(λ b. Some (vcons w ρ, b))$/(λ b. Some (vcons vnull ρ, b))/' \
  'bind-some (dfltOf rest) (λ b. Some (vcons w ρ, b)) q'
refused "a constructor that stores a null field" 's/(λ vs. Some (vcon c vs))$/(λ vs. Some (vcon c (vcons vnull vs)))/' \
  '(h.1, h.2, h.3, h.4, tf)'
refused "an if that hands back null" 's/(λ w. bind (pick w a b) (λ e. eval n P ρ e))$/(λ w. Some vnull)/' 'bind-some (pick s1.0 a b)'
refused "a value typing that lets null be any type" 's/^    Typed D S _ _ = ⊥$/    Typed D S vnull t = ⊤\n    Typed D S _ _ = ⊥/' 'typed-not-null'

bash "$here/scope.sh" "$work" --standalone || bad=1
flag=; [ $bad = 0 ] && flag=--proved
(cd "$repo" && python3 lang/compiler/proof/nonull/scope.py $flag) || bad=1
[ $bad = 0 ] && echo "all as expected"
exit $bad
