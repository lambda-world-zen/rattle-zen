#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
for opt in '' -O3; do
    cp policy.rt "$tmp/main.rt"
    for count in 9 10; do
        if [ "$count" = 10 ]; then sed -i '' 's/let mut total = 0usize/let mut total = 1usize/' "$tmp/main.rt"; fi
        ./rattle-mac $opt --app "$tmp/main.rt" -o "$tmp/app"
        file "$tmp/app" | grep 'Mach-O.*arm64'
        [[ $("$tmp/app" grant 2 /srv/team/a /tmp) = "$(printf 'true\nfalse\n%s' "$count")" ]]
    done
done
[[ $(find cache/rattle-mac -name '*.rti' | wc -l) -eq 14 ]]
echo 'Both profiles passed before and after the edit'
