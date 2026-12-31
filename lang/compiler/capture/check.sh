#!/bin/bash
# Report unsupported cases today. Use --strict to gate the future compiler.
set -eu
cd "$(dirname "$0")/../../.."
dir=lang/compiler/capture
case ${1:-} in ''|--strict) ;; *) exit 2;; esac
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
accepted=0 refused=0 gaps=0
for name in pure inside local joined capability impure closure detached; do
  file=$dir/$name.rz
  expected=$(sed -n '1s/^-- expect: //p' "$file")
  [[ -n $expected ]] || exit 2
  rc=0
  cp "$file" "$tmp/$name.gh"
  ./lang/gaucho check "$tmp/$name.gh" >"$tmp/out" 2>"$tmp/err" || rc=$?
  printf '%-12s ' "$name"
  if [[ $rc == 0 && $(cat "$tmp/out") == ok && ! -s $tmp/err ]]; then
    if [[ $expected == accept ]]; then
      echo accepted
      accepted=$((accepted+1))
      continue
    fi
    echo "LEAK accepted, expected $expected"
  elif [[ $rc == 1 && ! -s $tmp/out ]] && grep -Eq '\.gh:[0-9]+: |native Gaucho refused this program' "$tmp/err"; then
    if [[ $expected != accept ]] && grep -Fq -- "$expected" "$tmp/err"; then
      echo "refused as expected: $expected"
      refused=$((refused+1))
      continue
    fi
    echo "other refusal: $(cat "$tmp/err")"
    echo "             expected: $expected"
  else
    cat "$tmp/out" "$tmp/err" >&2
    exit 2
  fi
  [[ $name != pure ]] || exit 1
  gaps=$((gaps+1))
done
echo "$accepted/4 controls accepted, $refused/4 capture refusals, $gaps gaps"
[[ ${1:-} != --strict || $gaps == 0 ]]
