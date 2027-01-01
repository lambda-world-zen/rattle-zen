# Build Gaucho from this repository

Gaucho's compiler is written in Gaucho. This page builds it from the sources here, with no compiler of ours to download
and trust, and says which bytes to expect. Checked on 1 January 2027 from a fresh clone made without signing in, with
an empty cache, at the commit tagged `gaucho-2027-01-01`.

You need a Mac with Apple silicon, Apple's command line tools, Git, and [Rust](https://rustup.rs) with a default
toolchain (`rustup default stable`). Rust is used once, for the first step. The build needs the network the first time.

```sh
git clone https://github.com/lambda-world-zen/rattle-zen
cd rattle-zen
git checkout gaucho-2027-01-01
bash docs/gaucho/from-source.sh . ../gaucho-built
../gaucho-built/kit/gaucho run lang/examples/hello.gh
```

It took about eight minutes on a Mac mini. The full history is needed: a shallow clone lacks the older sources of steps 1 and 2.

## What the script does

1. The front end in `lang/`, written in Rust, builds an older Gaucho compiler from commit `e42f076aa`.
2. That older compiler builds today's compiler: **one**. It reads the library of commit `ee61447e1`.
3. One builds the same sources again: **two**. Two builds them once more: **three**.
4. Two and three must be the same bytes, or the script stops. Three becomes the `gaucho` command, which then runs the 17
   reference programs in this repository and compares what they print.

The signed compiler holds the versions of Apple's tools that linked it, so its hash depends on them. Two and three are
the same on any one Mac. The parts that Gaucho itself writes, the object files, were the same on both Macs we tried:

```text
SHA-256
67b4149fdbec0d0f2c3c6b4bd1b9f87138126dc7973f11b3bbfdcfa2f3f5fc62  two and three, SDK 15.1, linker 1115.7.3
019e2d457cfb9eef336f76dd877a26e015d49ff98f41b40b6adb004bbc2deb7b  two and three, SDK 15.5, linker 1167.5

610993cb4d6aeb4e9e18af98624b02315ef5935d0164f0f71e8990a654a7bda3  host.o
72a756f34b41848aae38f337decdb0eaeaa2e1e64f148e3a6946d4e99955861a  scheduler.o
98deb17edd41d8a637aec8da449ae3fbcdfd06a3768d5861492193860981e5cb  std.o
```

The script prints yours. The way from public sources was walked on the Mac with SDK 15.1. On the other the compiler was
built from a frozen older Gaucho compiler, which is not published. On the first Mac both ways gave the same three files,
so you lose nothing by not having it.

## What was checked on these sources

| Check | Result |
|---|---|
| Two and three, built again from a frozen older compiler | same signed bytes, same four object files |
| Reference programs | 20 of 20 print exactly what they should; 17 of them are in this repository |
| Programs with fibers | 15 of 15 runs |
| A compiler with one message changed | noticed, its hash differs |
| Wrong programs | each refused with the expected words |
| The editor's language server | every step of the scripted sessions, with programs of several files |
| A function called from one Mac on another, each way round | answered; a stranger, an altered greeting, a false identity and a function that asks for files are refused |

Against GHC and Cats Effect on the same Mac mini, with nothing else running, median of five warm runs, outputs compared first:

| Work | Gaucho | GHC | Cats Effect | Gaucho's speed against the faster |
|---|---:|---:|---:|---:|
| map and bind | 1.50 ms | 2.21 ms | 19.34 ms | 1.48 times |
| fork and join | 21.40 ms | 21.99 ms | 33.19 ms | 1.03 times |
| cancellation | 92.20 ms | 177.51 ms | 98.01 ms | 1.06 times |

Fork and join is close to a tie. 100,000 fibers were alive at once on 8 worker threads.

## What is proved, and what you still trust

Proved in Rattle, by its checker on Linux: the laws of the type class instances used here, that a well-typed program of
the typed core never evaluates to null, and the steps by which a fiber hands over its result. False versions of each are
refused. The proofs are in [lang/std/typeclass/proof](../../lang/std/typeclass/proof) and
[lang/compiler/proof/nonull](../../lang/compiler/proof/nonull), which says exactly what its model covers. The third, about fibers, is not in this repository yet.

Not proved, only checked by running: the compiler itself, its machine code, the memory counts and the fiber
scheduler. A build on a Mac checks no proof.

A function sent from another Mac is checked by the receiver's own compiler and must use no abilities. No system sandbox
stands around it yet, so call and serve only Macs you trust.

You trust:

- macOS, and Apple's linker and signing tool;
- Rust, Git, and the Rattle kit that `lang/gaucho` downloads for the first step. The kit is a prebuilt program, held to a
  fixed hash by [install-mac-v2.sh](../../lang/compiler/install-mac-v2.sh);
- that the older compiler does not hide something in what it builds. That two and three are equal shows the build repeats.
  It does not show that no step before them was tampered with.

## Not there yet

- No ready-made download: you build it, as above.
- The step that links and signs a program is a shell script.
- Only Apple silicon Macs.
