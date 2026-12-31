# Rattle Zen

Compile and run [hello](lang/examples/hello.rz) from the checkout root on Apple silicon with Python 3.9 or later.

```sh
./lang/rz run
```

The first run downloads the pinned Mac v2 compiler and cache kit. It needs network access and space under ~/Library/Caches/rattle-zen. Expected output follows.

```
Hello, Miguel and Franco!
42
```

Run `./lang/rz emit` to inspect the lowered code without installing the Mac kit. To keep the native executable, use `./lang/rz build lang/examples/hello.rz -o hello`.

## Gaucho, the self-hosted compiler (work in progress)

[gaucho/](gaucho) is the compiler for the language, now named Gaucho, written in Gaucho itself, with its own history. It is built once by the frozen seed compiler, then builds itself: stage two and stage three are the same bytes on an Apple silicon Mac. It has an ARM64 back end and Mach-O writer, frees memory by reference counts, runs fibers on its own scheduler, and includes an editor language server and a peer that runs functions sent from another Mac.

Not finished yet:

- **Build tools still outside Gaucho.** The driver that links and signs ([gaucho/compiler/macho/build.sh](gaucho/compiler/macho/build.sh)) is a shell script, the score and golden runners are Python and shell, and some checks beside the code are Python. Moving them into Gaucho is under way ([gaucho/tools](gaucho/tools) holds the first parts).
- **The older Python front end in `lang/`** remains until that move is done; it is the bootstrap described below.
- **No release yet:** no reproduced clean install from this repository and no published score for the current sources.

This section is updated as work lands; the code is pushed as it is committed, checked by running, not proved.

## What works

The [bootstrap compiler](lang/rz) accepts one main function with immutable bindings, natural numbers, text, addition and printing. Printing requires the Console ability. This small language has no null, unsafe blocks, raw pointers or foreign declarations. Optional values use Some and Nothing. Both cases must be handled by fold. Higher kinds and fibers are planned. The Mac build skips proofs.

## Compiler sources

The [backend](rattle/compiler) includes the two patches in the [Mac v2 build recipe](deploy/rattle/mac/BUILD.md), applied to qubitpage/rattle-windows at 31a6c67d5a6d033e9030105f54adb5ca9afe2735. The recipe fetches that original revision before patching. The driver uses the prebuilt release. Backend implementation features do not extend the .rz grammar.

The [ARM64 port](README-rattle-arm64.md) and [standard library cache](README-rattle-stdlib-cache.md) retain their Git histories. See the [upstream guide](README-PORT.md), [license](LICENSE) and [notices](NOTICE).

## Optional values

Run `./lang/rz run lang/compiler/nonull/absence.rz` to try [the example](lang/compiler/nonull/absence.rz). A present zero gives 0 and a missing number gives the explicit fallback 99.

```
main : Unit ->{Console} Unit
let count = Some(0)
print fold(count, 99, lambda n: n)
print fold(Nothing(Nat), 99, lambda n: n)
```

Run `python3 lang/compiler/nonull/check.py` for the native example and 16 rejected programs. The proof of preservation for the integrated typed core is still pending.

## Contributing upstream

For a fresh clone, configure the original Rattle repository once.

```sh
git remote add upstream https://github.com/anthropics/rattle.git
git fetch upstream
```

Start an upstream contribution with `git switch -c upstream-fix upstream/main`. Keep the patch focused and open the pull request against anthropics/rattle. The Rattle Zen frontend lives under `lang/`.
