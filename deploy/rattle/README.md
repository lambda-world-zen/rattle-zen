# Publishing the Rattle compiler (T107, Miguel #3600)

| Kit | Compiler runs on | Built from | Status |
|---|---|---|---|
| x86-64 | Linux, x86-64 with AVX2 | [anthropics/rattle](https://github.com/anthropics/rattle) `3237c1496bb7566637d2bacf51c67d8c984d4e56` | building since 05:23 ART, 29 December |
| arm64 Linux | Linux on arm64 | the fork below | starts by itself after the first |
| arm64 Mac | macOS on Apple processors | the fork below | the same |

**Why a fork.** Anthropic's Rattle makes programs for x86-64 Linux only, and the project takes no
contributions. The public fork [qubitpage/rattle-windows](https://github.com/qubitpage/rattle-windows)
adds arm64 by translating the finished x86-64 code. Its author reports the same results as x86-64 on all 466
of Anthropic's test programs on arm64 Linux, and 464 on a Mac. We build commit
`31a6c67d5a6d033e9030105f54adb5ca9afe2735` from source with our own upstream compiler, and use none of its binaries.

**What the arm64 kits lack.** They compile and optimize, but have no prover: that part is Rust code for x86-64
Linux. Proofs are checked on the x86-64 kit. BUILD.md must say that the fork is unofficial.

- `arm64.sh`: the second phase, on the same rented machine. `tools/rattle-build/job.py` starts it.
- `publish.py <folder>`: checksums, upload to `rattle/<upstream commit>/` in the household bucket, fetch back, compare.

**Before publishing:** each arm64 kit compiles `hello.rt` on the Mac mini (the Linux one in its container) and
prints the same line as x86-64. A kit that fails this is not published.
