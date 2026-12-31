# Gaucho in the forked Rattle compiler

This is the first step of [into-rattle.md](../../deploy/plans/lang/into-rattle.md): the forked Rattle compiler
reads `.gh` files through a front end written in ordinary Rust, and says where the first mistake is.
Nothing is lowered yet. `.rt` and `.rs` programs compile exactly as before.

| Path | What it is |
| --- | --- |
| `PIN` | the fork commit this applies to and the compiler that builds it |
| `gaucho/` | the new crate, copied to `rattle/compiler/gaucho` |
| `gaucho/src/front.rs` | the front end: tokens, definitions, names. Ordinary Rust that rustc checks as is |
| `gaucho/src/lib.rt` | the crate root, which only names `front`, so Rattle builds `front.rs` with its Rust dialect |
| `dispatch.patch` | `rattle check FILE.gh` in both commands of the fork (`bootstrap` and `rattle`), shown with Rattle's own error printer (`cli/src/gaucho.rt`) |
| `build.sh` | builds the fork's bootstrap command twice, without and with Gaucho |
| `check.sh` | rustc on `front.rs`, every example against its `.out`, and MIR of a `.rt` and a `.rs` crate compared between the two compilers |
| `examples/` | two accepted programs, five refused, and the two crates that must not change |

## Run it

```sh
git clone https://github.com/lambda-world-zen/rattle-zen fork
lang/fork/build.sh fork KIT/rattle ANTT work     # about 3 minutes per compiler on 4 cores
lang/fork/check.sh work rustc
work/gaucho/out/bootstrap check lang/fork/examples/hello.gh
```

`KIT/rattle` is the x86 Linux kit's compiler (COMPILER `f33002fb…`). `ANTT` is the antt built at the same
commit, which only writes the three generated crates. Everything is built `--unproved`, as stage 1 of the
fork's own bootstrap is.

## What a user sees

```
$ bootstrap check hello.gh
hello.gh: 2 definitions checked, main among them; lowering to Rattle comes next

$ bootstrap check unknown-name.gh
error: `anwser` is not defined
 --> unknown-name.gh:2:14
  |
2 | main = print anwser
  |              ^^^^^^

found 1 error
```

## Why commit 3237

The fork's newest commits add a Windows target (`#![targets("x86_64-linux", "x86_64-windows")]` in
`library/core`). The only Linux compiler here, the x86 kit's, refuses it ("unknown target"). 3237 is
the revision that kit, the Mac v2 kit and the stdlib cache are built from. Moving to the fork's head
needs one full bootstrap of that head from AnTT, then the same patch.

## Measured on 30 December 2026, VPS, 4 cores

- The unchanged fork's bootstrap command took 2 min 30 s; the one with Gaucho, 2 min 20 s.
- A second build from a fresh clone gave the same bytes: unchanged `8dc1872f…`, with Gaucho `cdca8437…`
  (sha256 of `bootstrap`).
- `check.sh`: rustc ok, all 7 examples exact, `.rt` and `.rs` MIR the same bytes after the header line
  (the header names the compiler that wrote the file, so it differs).
