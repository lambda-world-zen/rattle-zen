# Bytes and text

Gaucho's standard bytes and Unicode text, in two halves.

- `text.rt` is the native module the compiler lowers to. Bytes are `&[u8]`; `Text` holds bytes that are known to be
  UTF-8. It has length, `at` (None past the end), `slice` (None unless `from <= to <= length`), concatenation and
  bytewise comparison for bytes; strict UTF-8 decoding and encoding; and text built from bytes or code points, its
  length in characters and bytes, slicing at byte offsets (None inside a character), concatenation and comparison.
- Decoding refuses overlong forms, surrogates, code points past 10FFFF, stray continuation bytes and cut-off
  sequences, and the error names the byte where the bad sequence starts: `InvalidUtf8 2`. Encoding names the
  position of the first code point that is not a character: `InvalidCodePoint 1`.
- `text.gh` is the library on top: `TextError`, `Order`, and functions written only with the primitives
  (`firstByte`, `lastBytes`, `explain`, `readText`, `before`, `sameText`). The primitives' types are listed at its top.

`check.sh` tests the native half against every `utf8`, `at`, `slice` and `compare` line of
`tools/gaucho-basics/expected.txt` and the lines of `cases.txt`, and shows that seven wrong versions of the module
(overlong accepted, surrogate accepted, offset off by one, slice end clamped, shorter-first comparison, slice inside a
character, surrogate encoded) are each noticed. On a Mac it also type-checks the library with stand-ins for
the primitives, runs `example.gh` over it with `gaucho run`, which must print `example.out` exactly, and shows three
misuses refused: bytes used as text, a decoding result used without looking at the error, and `bytesAt`
used without handling None.

Not done here: the compiler does not know `Bytes`, `U8` or these primitives yet, nor that Gaucho's `Text` is this
module's `Text`. Wiring that in is the compiler's part of the work. Until then a Gaucho program
cannot call `text.rt`: the library runs only over the check's stand-ins, where `textConcat` really joins and all
the others return a fixed answer. So the run shows that the library's own functions compile and handle a `Result`, not
that Gaucho decodes bytes; that is shown for `text.rt` alone. `tools/gaucho-std-wired` holds the program that must
run once the wiring is done.
