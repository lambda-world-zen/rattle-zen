# Rattle with a prebuilt standard library

Rattle can take a crate that is already built: name it by its `.rti`, with its `.rtc`, `.rtg`, `.rts`
and `.rtb` beside it (upstream `compiler/backend/README.md`). `prebuild.sh KIT OUT` builds the seven
standard library crates that way once per compiler, in 9.5 s on the VPS; after that every build names
them `core=OUT/core.rti … std=OUT/std.rti` instead of compiling their source again.

Published beside the x86-64 kit: `rattle-x86_64-linux-std.tar.gz` (12 MB, sha256 `18d286cd…9462`,
listed in the bucket's SHA256SUMS), for compiler sha256 `f33002fb…47e0`.

`linux.json`, VPS x86-64, 29 Dec 2026, median of 5 runs in alternating order, every program's output
checked against Rust's (`bench.py`):

| ms | Rust | Rattle, std from source | Rattle, std prebuilt |
|---|---:|---:|---:|
| Small program, clean dev build | 169 | 1,324 | **33** |
| Small program, clean optimised build | 246 | 1,418 | **245** |
| Small program, one-line rebuild | 153 | 5.6 | **4.9** |
| Large program (26,000 lines), clean dev build | 1,117 | 1,415 | **133** |
| Large program, clean optimised build | 21,691 | 1,676 | **552** |
| Large program, one-line rebuild | 726 | 33 | **29** |

The VPS was doing other work, so the size of each gap means more than the exact figure.
