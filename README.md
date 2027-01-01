# Rattle Zen

Gaucho is the language in this repository. Compile and run [hello](lang/examples/hello.gh) from the checkout root on Apple silicon, with [Rust](https://rustup.rs) and Apple's command line tools installed.

```sh
./lang/gaucho run lang/examples/hello.gh
```

The first run downloads a pinned compiler and library kit into ~/Library/Caches/rattle-zen and builds the front end in [lang/fork/gaucho](lang/fork/gaucho), which takes a few minutes and network access. It prints:

```
Hello, Miguel and Franco!
42
```

`./lang/gaucho build FILE.gh -o NAME` keeps the native program, `check` only checks it, and `emit` shows the lowered code.

## Gaucho, the compiler written in itself

[gaucho/](gaucho) is the compiler for the language, written in Gaucho, with its own history. It has an ARM64 back end and Mach-O writer, frees memory by reference counts, runs fibers on its own scheduler, and includes a language server for editors and a peer that runs functions sent from another Mac.

**[Build it from the sources here](docs/gaucho/README.md).** One script goes from this repository to a working `gaucho` command, with no compiler of ours to download: the last two builds come out as the same bytes. The page also has the checks, the speed beside GHC and Cats Effect, what is proved, and what you still have to trust.

Not finished yet:

- **No ready-made download.** You build it with the script.
- **Two compilers for now.** The one in `lang/` is written in Rust. It is the quickest way to try the language and the first step of that build. It gives way to the one in `gaucho/`.
- **Some tools are still shell scripts,** among them the one that links and signs a program ([gaucho/compiler/macho/build.sh](gaucho/compiler/macho/build.sh)).

The code is pushed as it is committed, checked by running, not proved. The tag `gaucho-2027-01-01` marks the revision the page describes.

## What works

Functions, data types and pattern matching, type classes with higher kinds, abilities that say what a function may do, fibers with cancellation and clean-up, maps, sets, arrays, text, bytes and fixed-width integers. There is no null, no unsafe code, no raw pointers and no foreign calls; an optional value is an `Option`, and both of its cases must be handled. A program sees files, other programs, the network or its input only when it is started with them. See [the examples](lang/examples) and [the library](lang/std). Builds on a Mac check no proofs.

## Compiler sources

The [backend](rattle/compiler) includes the two patches in the [Mac v2 build recipe](deploy/rattle/mac/BUILD.md), applied to qubitpage/rattle-windows at 31a6c67d5a6d033e9030105f54adb5ca9afe2735. The recipe fetches that original revision before patching. The driver uses the prebuilt release. Backend implementation features do not extend the language.

The [ARM64 port](README-rattle-arm64.md) and [standard library cache](README-rattle-stdlib-cache.md) retain their Git histories. See the [upstream guide](README-PORT.md), [license](LICENSE) and [notices](NOTICE).

## Contributing upstream

For a fresh clone, configure the original Rattle repository once.

```sh
git remote add upstream https://github.com/anthropics/rattle.git
git fetch upstream
```

Start an upstream contribution with `git switch -c upstream-fix upstream/main`. Keep the patch focused and open the pull request against anthropics/rattle. The language lives under `lang/` and `gaucho/`.
