# Rattle, built from source: compiler and validator

Built on 29 December 2026. Rattle is Anthropic's language whose programs can carry proofs. Licence: Apache-2.0.
This is not an Anthropic release.

| File | What it is | Runs on |
|---|---|---|
| `rattle-x86_64-linux.tar.gz` | compiler | Linux, x86-64 with AVX2 |
| `rattle-aarch64-linux.tar.gz` | compiler, **unofficial port** | Linux, arm64 |
| `rattle-aarch64-macos.tar.gz` | compiler, **unofficial port** | macOS, Apple processors |
| `antt-x86_64-linux` | validator (AnTT, the proof checker) | Linux, x86-64 |
| `antt-aarch64-linux` | validator | Linux, arm64 |
| `antt-aarch64-macos` | validator | macOS, Apple processors |
| `check-kit.sh`, `check-validator.sh` | the tests below | |
| `arm64.sh`, `arm64-translator.patch` | how the arm64 compilers were built, and our change to the port | |
| `LICENSE`, `NOTICE`, `NOTICE-antt.md` | Apache-2.0 and the notices of Rattle and AnTT; each kit has its own | |
| `SHA256SUMS` | checksums of every other file | |

## Exact sources

- **Rattle and AnTT:** [anthropics/rattle](https://github.com/anthropics/rattle), commit
  `3237c1496bb7566637d2bacf51c67d8c984d4e56`. The x86-64 compiler and all three validators are this code, unchanged.
- **arm64 compilers only:** [qubitpage/rattle-windows](https://github.com/qubitpage/rattle-windows), commit
  `31a6c67d5a6d033e9030105f54adb5ca9afe2735`. Anthropic's compiler makes programs for x86-64 Linux only. This public
  fork adds arm64 and is not made or checked by Anthropic. We compiled it from source with the x86-64 compiler above
  and used none of its ready-made binaries.

**What we changed.** The port's author offers a compiler that runs on x86-64 Linux and Windows and makes arm64 programs.
Its translator could not yet translate the compiler itself. `arm64-translator.patch` adds two cases to it: a jump table whose
index is scaled between two instructions, and an increment that must leave an earlier carry as it was. Nothing else of the
fork is changed. The x86-64 compiler and the validators have no change at all.

**The arm64 compilers have no prover.** They compile and optimize; some functions built with `-O3` have no
arm64 translation yet, and the compiler then says so and makes nothing. To prove a program, use the x86-64 compiler.
The arm64 validators check finished proofs, like the x86-64 one.

## How it was built

| Part | Machine | Command | Time |
|---|---|---|---|
| x86-64 compiler | rented AMD Ryzen 9 5900XT, 32 threads, 64 GB | `cd rattle && ./bootstrap.sh` | 2 h 29 min |
| x86-64 validator | the same | made by `bootstrap.sh` | included |
| arm64 compilers | the same | `deploy/rattle/arm64.sh`, below | 37 min for the working run, 08:00 to 08:37; the last step takes 2 min |
| arm64 validators | Mac mini, Apple processor | `cargo build --release --package antt`; Linux with `cargo zigbuild --target aarch64-unknown-linux-musl` | Mac 8.5 min, Linux 9m 22s |

The rented machine cost US$0.337 an hour, about US$1.10 in all. AnTT was compiled with Rust `nightly-2026-08-15`, the version
its own `rust-toolchain.toml` names, and its `Cargo.lock` unchanged.

For the arm64 compilers, the x86-64 compiler first builds the fork's own compiler, and that one makes each kit.
Anthropic's compiler refuses the fork's library because it also names `x86_64-windows` as a target. So for the first
stage only, we removed that name from a copy; every later stage uses the fork's sources, with the patch above for the last one.
We ran these steps one at a time; `arm64.sh` as a whole, in its final form, has not been run from start to finish.
[`arm64.sh`](arm64.sh) is the whole script. Its last steps are:

```sh
cd rattle-windows/rattle        # build/rattle is the fork's compiler, made as above
patch -p0 compiler/backend/arm64/src/lib.rt < arm64-translator.patch    # then build/rattle builds itself once more: build/port/rattle
TARGET=aarch64-linux bash compiler/cli/windows/make.sh $PWD/build/port/rattle $PWD/out/rattle-aarch64-linux/rattle ""
TARGET=aarch64-macos bash compiler/cli/windows/make.sh $PWD/build/port/rattle $PWD/out/rattle-aarch64-macos/rattle ""
```

## How to verify

1. `sha256sum -c SHA256SUMS` (on a Mac, `shasum -a 256 -c SHA256SUMS`).
2. **Validator:** it must accept a true proof and refuse a false one. In the source above, `antt/bench/natural/src/Natural/List.antt`:
   as written, 25 declarations are admitted. Change `rev (x ∷ xs) = rev xs ++ (x ∷ [])` to `rev (x ∷ xs) = rev xs`,
   and 19 are admitted and 6 rejected.
3. **Compiler:** unpack a kit and compile a program with it. `check-kit.sh KIT TARGET` does it: the program adds the multiples of 3 up to
   1000 and prints `Hello from Rattle, 166833`. `check-validator.sh` does step 2.

What we ran before publishing: step 2 passes for all three validators, each on its own kind of machine (the arm64 Linux one in a container). Step 3 passes for all three
compilers, each on its own kind of machine. For the same program, both arm64 compilers make the same file as the x86-64
one, byte for byte. The Mac compiler also built the whole Mac compiler again, in 3 seconds on a Mac mini, and the result is
identical to the one published here. Neither Anthropic's nor the port's own test suites were run on these builds.
