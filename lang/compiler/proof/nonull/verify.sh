#!/bin/bash
# Reproduce the linked core independently on Linux. No path or shell
# command comes from the archive of proof modules.
set -euo pipefail
export LC_ALL=C
here=$(realpath "$(dirname "$0")")
repo=$(realpath "$here/../../../..")
rev=${1:?revision}
bundle=$(realpath "${2:?Mac proof stream}")
exports=${3:-}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$repo"
kit=/mnt/data/zen-rattle/x86/rattle-x86_64-linux
source=${RATTLE_PROVE:-/mnt/data/zen-rattle/prove}
base=$source/work
[[ $rev =~ ^[a-f0-9]{40}$ ]]
exec 3<"$bundle"
IFS= read -r header <&3
[[ $header == $'nonull-v2\t'"$rev" ]] || { echo "wrong proof revision" >&2; exit 1; }

eval "$(sed -n '/^libraries=(/,/)$/p' "$repo/core-rattle/prove.sh")"
logic=()
for it in "${libraries[@]}"; do
  folder=${it#*=}; [[ $folder = antt/* ]] || folder=rattle/logic/$folder
  logic+=(--logic "${it%%=*}=$source/$folder/src")
done
r() {
  local step=$1; shift
  timeout -k 5 120 "$kit/rattle" "$step" --crate-name nonull_core --threads 2 --logic-hashes "$base/hashes" "${logic[@]}" \
    --checked-logic "$base/logic" --contracts "$base/core.contracts" "$@"
}
named() { (cd "$3" && find "$2" -name '*.antt' | sort) | while read -r f; do echo "$1"; echo "${f#"$2"/}=$3/$f"; done; }
prove() { # <crate folder> <output, without its extension>
  "$kit/rattle" interface --crate-name nonull_core --interface "$base/core.rti" --codegen-interface "$base/core.rtc" \
    --output "$2.rti" --codegen-output "$2.rtc" "$1/src/lib.rt" || return 1
  local files; mapfile -t files < <(named --spec specs "$1"; named --antt proofs "$1")
  r theorem --untracked --interface "$base/core.rti" "${files[@]}" --output "$2.theorem" "$1/src/lib.rt"
}

receive() {
  local expected=$1 input=$2 name digest payload
  IFS=$'\t' read -r name digest payload <&3
  [[ $name == "$expected" && $digest == "$(sha256sum <"$input" | cut -d' ' -f1)" ]] ||
    { echo "$expected: wrong program or core" >&2; exit 1; }
  printf '%s' "$payload" | base64 -d >"$work/module"
  [[ -s $work/module ]]
}

check_module() {
  local name=$1 crate=$work/$1
  mkdir "$crate"
  cp -R "$here"/{src,specs,proofs} "$crate/"
  cp "$work/module" "$crate/proofs/Program.antt"
  printf '\npub mod Program\n' >>"$crate/proofs/Lib.antt"
  echo "proving $name" >&2
  if prove "$crate" "$crate/out" 3<&- >"$crate/log" 2>&1 && [[ -s $crate/out.theorem ]]; then
    [[ $name != missing-field ]] || { echo "accepted missing field" >&2; exit 1; }
    echo "pass  $name: program-ok and main-never-null"
  elif [[ $name == missing-field && ! -e $crate/out.theorem ]] &&
       grep -qF 'has0 = ' "$crate/log" && grep -qF 'expected type `⊥`' "$crate/log"; then
    echo "pass  refused by the prover: missing-field: has0"
  else
    echo "failed to prove $name" >&2
    head -20 "$crate/log" >&2
    exit 1
  fi
}

bash "$here/export.sh" "$work/export" >&2
std=lang/std/typeclass
for file in lang/examples/hello.rz "$std"/examples/*.rz lang/compiler/core/examples/*.rz "$here"/programs/*.rz; do
  name=${file##*/}
  name=${name%.rz}
  "$work/export" "$std/prelude.rz" "$std/concurrent.rz" "$file" >"$work/core"
  receive "$name" "$work/core"
  cat "$work/module" >>"$work/terms"
  printf 'export\t%s\t%s' "${file#"$repo"/}" "$(sha256sum <"$work/core" | cut -d' ' -f1)"
  if [[ -n $exports ]]; then cp "$work/core" "$exports/$name.json"; fi
  echo
  check_module "$name"
done
receive missing-field "$here/programs/refused/missing-field.json"
check_module missing-field
for name in null-literal null-operation; do
  receive "$name" "$here/programs/refused/$name.json"
  case $name in
    null-literal) reason='None is not a value of the model' ;;
    null-operation) reason='the operation nullPointer is not in the model' ;;
  esac
  printf 'definition 0: %s' "$reason" | cmp - "$work/module"
  echo "pass  refused by the translator: $name: $reason"
done
while IFS=$'\t' read -r kind category item <&3; do
  [[ $kind == seen ]] || break
  [[ $category == form || $category == primitive ]] && [[ $item =~ ^[a-zA-Z]+$ ]] || exit 1
  printf "%s %s\n" "$category" "$item" >>"$work/seen"
done
[[ -s $work/seen ]]
footer=$kind
[[ $footer == complete && $(wc -c <&3) == 0 ]]
bash "$here/scope.sh" "$work"
control=lang/examples/concurrent.rz
rc=0
"$work/export" "$std/prelude.rz" "$std/concurrent.rz" "$control" >"$work/out" 2>"$work/error" || rc=$?
[[ $rc == 1 && ! -s $work/out && $(cat "$work/error") == 'Error: "Io outside sequential proof"' ]] ||
  { echo 'Io control did not fail as expected' >&2; exit 1; }
echo "pass  Io outside sequential proof"
cat "$work/observed"
sed 's/^/operation /' "$work/ops"
echo "all as expected"
