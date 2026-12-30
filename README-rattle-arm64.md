# Rattle on Apple silicon and arm64 Linux

## Install on a Mac

On an Apple silicon Mac with Python 3, run this from the repository root.

```sh
bash deploy/rattle/mac/install.sh
```

The [installer](deploy/rattle/mac/install.sh) creates `./rattle-mac-v2` with the compiler, validator, debug and optimized standard libraries, and the `rattle-mac` helper. It verifies each download and runs the folder-permission example. To compile your own program, run `./rattle-mac-v2/rattle-mac --app main.rt -o app`.

[Mac v2 downloads](https://huggingface.co/buckets/miguelemosreverte/mr-pinpin-archive/tree/rattle/3237c1496bb7566637d2bacf51c67d8c984d4e56/mac-v2) · [SHA-256 checksums](https://huggingface.co/buckets/miguelemosreverte/mr-pinpin-archive/resolve/rattle/3237c1496bb7566637d2bacf51c67d8c984d4e56/mac-v2/SHA256SUMS) · [Build instructions and measurements](deploy/rattle/mac/BUILD.md)

## What changed in Mac v2

The original incremental linker wrote x86-64 Linux executables on a Mac. The [patch](deploy/rattle/mac/incremental-target.patch) keeps incremental compilation and uses the Mac linker to write a fresh executable after each edit. The [rebuild check](deploy/rattle/mac/check-incremental.sh) verifies the executable format and the result after three one-line edits in one compiler process. All three edits produced native arm64 programs on both the MacBook Air and Mac mini. The Air took 28–38 ms per edit in this example.

The installer reuses the [original library package and helper](deploy/rattle/mac-cache/) and replaces the compiler. Use the installer above for the fixed version.

## Port and limits

These unofficial builds use [Anthropic’s Rattle](https://github.com/anthropics/rattle) and the [arm64 fork](https://github.com/qubitpage/rattle-windows) with our [translator patch](deploy/rattle/arm64-translator.patch). The arm64 compilers cannot generate proofs. The validator checks existing proofs. The Mac v2 checks cover the example above. The full upstream test suites have yet to run on this build.

See the [original build notes](deploy/rattle/BUILD.md) and [compiler kits, validators and checksums](https://huggingface.co/buckets/miguelemosreverte/mr-pinpin-archive/tree/rattle/3237c1496bb7566637d2bacf51c67d8c984d4e56) for arm64 Linux and the original Mac build.

[Apache License 2.0](LICENSE)
