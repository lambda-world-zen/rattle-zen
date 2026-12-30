# Rattle on Apple silicon Macs, with incremental rebuilds (mac-v2)

One command on an Apple silicon Mac with Python 3:

    curl -fsSL https://huggingface.co/buckets/miguelemosreverte/mr-pinpin-archive/resolve/rattle/3237c1496bb7566637d2bacf51c67d8c984d4e56/mac-v2/install.sh | bash

It installs the compiler, the antt validator, the prebuilt standard library (debug and optimized) and the `rattle-mac` helper
into `./rattle-mac-v2`. Every download is checked against its SHA-256. Before it finishes, it runs two checks:

1. the helper builds the folder-permission program with the prebuilt library, debug and `-O3`, before and after a one-line edit;
2. one `rattle build --incremental` process builds the same program, then rebuilds it after three one-line edits. Each
   result must be a Mac arm64 program that runs and prints the edited answer.

## What was wrong, and the fix

The published Mac compiler (`../rattle-aarch64-macos.tar.gz`, from the unofficial port) wrote an x86-64 Linux file whenever it
built with `--incremental` or `--watch`, even with `--target aarch64-macos`. A normal build calls the target's own linker,
but the incremental build had its own linker, which patches the previous executable in place and only knows the x86-64 Linux
format. `incremental-target.patch` (one file, `compiler/cli/rattle/src/build/executable.rt`) makes the incremental build
send every target other than x86-64 Linux to the same linker a normal build uses. It still recompiles only what an edit
reaches, but it writes the program again in full, without patching in place. x86-64 Linux keeps patching in place.

## Measured on the Mac mini (M4) and the MacBook Air, 29 December 2026

| `check-incremental.sh`, folder-permission program | published compiler | fixed compiler |
|---|---|---|
| first build | x86-64 Linux file, can't run | Mac arm64 program, 646 ms |
| rebuild after a one-line edit (3 edits) | — | Mac arm64 program, 31–32 ms each, right answer each time |
| MacBook Air: first build, then 3 edits | — | Mac arm64 program, 843 ms, then 28–38 ms, right answer each time |

## Files

| file | what |
|---|---|
| `install.sh` | the one command above; it uses `../mac-v1/install.sh` for the validator, library and helper |
| `rattle-aarch64-macos` | the fixed compiler, a Mac arm64 executable, SHA-256 `8fb2ba0bb523929fd30d1b4f2ce57b57423108b49649cd0da80c0ce3863c177f` |
| `check-incremental.sh` | check 2 above; `bash check-incremental.sh RATTLE LIBRARY policy.rt` |
| `incremental-target.patch` | the fix, against the port's source |
| `build.sh` | rebuilds the fixed compiler from source |

## How it was built

The source is github.com/qubitpage/rattle-windows at `31a6c67d5a6d033e9030105f54adb5ca9afe2735` with `../arm64-translator.patch`
(as for every published arm64 compiler) and `incremental-target.patch`. The three crates that the port's bootstrap generates were
written on x86-64 Linux with the published x86-64 validator, because macOS ships bash 3.2 and BSD tools that those scripts
can't use. The published Mac compiler then compiled the whole compiler on the Mac mini, with the port's own
`compiler/cli/windows/make.sh` argument list, at its standard level, using 1.5 GB of memory. `build.sh` repeats both steps.

These builds use `--unproved`: the Mac port can't make proofs. The validator checks existing proofs. Neither Anthropic's nor
the port's own test suites were run on this build. License: Apache-2.0, as the port and Rattle; see the notices in the kit.
