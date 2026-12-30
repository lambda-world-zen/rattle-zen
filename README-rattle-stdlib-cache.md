# Rattle with a prebuilt standard library

[Rattle](https://github.com/anthropics/rattle) can take a crate that is already built: name it by its `.rti`,
with its `.rtc`, `.rtg`, `.rts` and `.rtb` beside it. Out of the box most build commands hand it the
standard library's source every time, so every clean build compiles it again. This builds the seven
standard library crates once per compiler and reuses them.

```sh
research/rattle-core/stdlib-cache/prebuild.sh KIT OUT      # KIT holds rattle and library/; about 10 s
rattle build --unproved --crate-name app --output app --library-crates core,os,access,global,alloc,heap,std \
  core=OUT/core.rti os=OUT/os.rti access=OUT/access.rti global=OUT/global.rti \
  alloc=OUT/alloc.rti heap=OUT/heap.rti std=OUT/std.rti app=main.rt,core,std
```

Ready-built for the official x86-64 Linux compiler: `rattle-x86_64-linux-std.tar.gz` (12 MB) in
[the public bucket](https://huggingface.co/buckets/miguelemosreverte/mr-pinpin-archive/tree/rattle/3237c1496bb7566637d2bacf51c67d8c984d4e56), checksum in its `SHA256SUMS`. Mac builds: `mac-v1/` in the same place.

## Measured (x86-64 Linux, median of 5 alternating runs, every output checked against Rust)

| ms | Rust | Rattle, std from source | Rattle, std prebuilt |
|---|---:|---:|---:|
| Small program, clean dev build | 169 | 1,324 | **33** |
| Small program, clean optimised build | 246 | 1,418 | **245** |
| Small program, one-line rebuild | 153 | 5.6 | **4.9** |
| 26,000-line program, clean dev build | 1,117 | 1,415 | **133** |
| 26,000-line program, clean optimised build | 21,691 | 1,676 | **552** |
| 26,000-line program, one-line rebuild | 726 | 33 | **29** |

Raw samples: `research/rattle-core/stdlib-cache/linux.json`; harness: `bench.py`. The machine was shared,
so the size of each gap means more than the exact figure. Apache-2.0, like Rattle.
