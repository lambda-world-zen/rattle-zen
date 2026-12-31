# Sourced by both comparisons. Run bootstrap.sh mac from a Zen checkout
# to send the same inputs through run-heavy, whose archives have no Git.
pin=70271491c9ae6c6c86d1cbd53a6397071af7d93e
if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
  set -euo pipefail
  [[ ${1:-} == mac ]] || { echo "usage: bash $0 mac" >&2; exit 2; }
  cd "$(dirname "$0")/../../../.."
  tmp=$(mktemp -d "${ZEN_SCRATCH:?}/oracle.XXXXXX")
  trap 'rm -rf "$tmp"' EXIT
  # No ref or working tree contains a restored compiler.
  tree=$(
    export GIT_INDEX_FILE="$tmp/index"
    git read-tree HEAD
    for part in compiler std examples; do
      git read-tree --prefix="historical/$pin/lang/$part/" "$pin:lang/$part"
    done
    git write-tree
  )
  rev=$(git commit-tree "$tree" -p HEAD -m "Disposable comparison against $pin")
  tools/run-heavy.sh --kind tests --needs rust --commit "$rev" --paths historical lang/fork/gaucho -- bash -c '
    export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
    rc=0
    for pass in syntax check; do bash lang/fork/gaucho/tools/$pass-check.sh || rc=1; done
    exit "$rc"'
  exit
fi

base="$root/historical/$pin"
if [[ ! -d $base ]]; then
  base="$tmp/historical"
  mkdir "$base"
  git -C "$root" archive "$pin" lang/compiler lang/std lang/examples | tar -x -C "$base"
fi
# Keep the oracles in their original relative location for Python imports.
oracle="$tmp/reference/lang/fork/gaucho/tools"
mkdir -p "$oracle"
ln -s "$base/lang/compiler" "$tmp/reference/lang/compiler"
ln -s "$base/lang/std" "$tmp/reference/lang/std"
cp "$here/"*_oracle.py "$oracle/"
cd "$base"
files=()
while IFS= read -r f; do
  files+=("$f")
done < <(find lang -name '*.rz' | LC_ALL=C sort)
[[ ${#files[@]} == 66 ]] || { echo "incomplete bootstrap corpus" >&2; exit 1; }
