#!/bin/bash
# from-source.sh CHECKOUT FOLDER: Gaucho from this repository's sources alone, on Apple silicon with Rust, Git and Apple's
# command line tools. No prebuilt Gaucho compiler is used. The front end in lang/ builds an older Gaucho compiler out of
# this repository's history; that one builds today's (one); one builds two and two builds three, which must be the same
# bytes. FOLDER/kit is then the gaucho command.
set -euo pipefail; export LC_ALL=C
[[ $# == 2 && $(uname -sm) == 'Darwin arm64' ]] || { echo 'usage on Apple silicon: from-source.sh CHECKOUT FOLDER' >&2; exit 64; }
top=$(cd "$1" && pwd -P); mkdir "$2"; work=$(cd "$2" && pwd -P); cd "$work"
# The older compiler, and the library it reads, which is older still.
older=e42f076aa63ed5e825588c4ec6bcaef4ec47f7c1
library=ee61447e1632e4fee6b114b6991179c246dc02a5
say() { echo "$SECONDS s: $*"; }
mkdir older sources sources/library
git -C "$top" archive "$older" compiler runtime ':(exclude)**/check/**' ':(exclude)runtime/core-wired/**' | tar xf - -C older
GAUCHO_HOME=$work/home "$top/lang/gaucho" build older/compiler/main.gh -o "$work/step" > step.log 2>&1 || { tail -30 step.log; exit 1; }
say "the older compiler, built by the front end in lang/"
g=$top/gaucho
(cd "$g/compiler" && find . -name '*.gh' -type f ! -path '*/check/*' -print | tar cf - -T -) | tar xf - -C sources
mkdir sources/std; cp "$g"/std/*.gh sources/std/; cp "$g"/std/{prelude,concurrent,host,integers,text}.gh sources/library/
echo 'object main.gh' > sources/job
stage() { cp -R sources "$3.in"; bash "$1/macho/build.sh" "$work/$2" "$work/$3.in" "$work/$3" > "$3.log" 2>&1 || { tail -30 "$3.log"; exit 1; }; say "$3, built by $2: $(shasum -a 256 "$3" | cut -d' ' -f1)"; }
mkdir now; mv sources/library/* now/
for f in typeclass/prelude.rz typeclass/concurrent.rz host/host.gh integers/integers.gh text/text.gh; do
  n=${f##*/}; git -C "$top" show "$library:lang/std/$f" > "sources/library/${n%.*}.gh"
done
stage "$work/older/compiler" step one
mv now/* sources/library/; rmdir now
stage "$g/compiler" one two
stage "$g/compiler" two three
cmp two three
(cd two.objects && shasum -a 256 host.o scheduler.o std.o)
bash "$g/tools/install.sh" "$work/three" "$work/kit" > kit.log 2>&1 || { tail -30 kit.log; exit 1; }
# The reference programs that this repository has; three of the twenty are kept elsewhere. The command wants the list
# named from the folder the programs are named from.
cd "$top"; list=.gaucho-programs; trap 'rm -f "$top/$list"' EXIT
while read -r program wanted lend; do [[ ! -f $program ]] || echo "$program $wanted${lend:+ $lend}"; done < gaucho/tools/check/programs > "$list"
"$work/kit/gaucho" test "$list" > "$work/test.log" 2>&1 || { tail -30 "$work/test.log"; exit 1; }
tail -1 "$work/test.log"
say "two and three are the same bytes; the command is $work/kit/gaucho"
