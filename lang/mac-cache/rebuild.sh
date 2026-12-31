#!/bin/bash
# Run on Apple silicon with rustc and an existing Mac v2 kit.
set -euo pipefail
export LC_ALL=C
[[ $(uname -sm) == 'Darwin arm64' ]]
kit=${1:-"$HOME/Library/Caches/rattle-zen/mac-v2"}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export PATH="$HOME/.cargo/bin:$PATH"
rustc --edition=2021 "$(dirname "$0")/main.rs" -o "$tmp/gaucho-cache"
mkdir "$tmp/kit" "$tmp/bin"
cp -R "$kit/rattle-aarch64-macos" "$kit/cache" "$tmp/kit/"
cd "$tmp"
snapshot() {
  (cd kit/cache && find . -type f | sort | xargs stat -f "%i %m %z %N" && find . -type f | sort | xargs shasum -a 256)
}
snapshot >before
[[ $(find kit/cache -name '*.rti' | wc -l) -ge 14 ]]
# Empty search path and deny absolute Python interpreter launches too.
for opt in '' -O3; do
  for n in 42 43; do
    printf '#![dialect(Rust)]\n#![targets("x86_64-linux")]\nfn main() { println!("{}", %susize); }\n' "$n" >main.rt
    env -i PATH="$PWD/bin" /usr/bin/sandbox-exec -p '(version 1)(allow default)(deny process-exec (regex #"[Pp]ython"))' \
      "$PWD/gaucho-cache" kit $opt --app main.rt -o app
    file app | grep 'Mach-O.*arm64'
    printf '%s\n' "$n" >expected
    ./app >actual
    cmp expected actual
    cat actual
    snapshot >after
    cmp before after
  done
done
echo "Both profiles reused the same $(find kit/cache -type f | wc -l | xargs) files, Python excluded"
