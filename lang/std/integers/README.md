# Fixed-width numbers

`U8`, `U32`, `U64` and `I64` for Gaucho, with one rule: a number is never silently wrong. An operation that can fail
answers a `Result` with the reason, and the ones that wrap are called `wrapping`.

| File | What it is |
|---|---|
| `integers.gh` | What a Gaucho program sees: `NumberError` and the class `Fixed`, with an instance per type |
| `integers.rt` | The native operations, which lowered programs carry |
| `example.gh`, `example.out` | A program written once for every width |
| `check.sh` | Compares every number line of `tools/gaucho-basics/expected.txt`, with wrong versions as controls |

- `checkedAdd`, `checkedSub`, `checkedMul` answer `Overflow`.
- `divide` rounds toward zero and `remainder` takes the sign of the left number. Zero on the right is `DivideByZero`;
  the smallest `I64` divided by -1 is `Overflow`, and its remainder is 0.
- `shiftLeft` drops the bits that leave, `shiftRight` keeps the sign of an `I64`, and an amount of the width or more is
  `ShiftTooLarge`. The amount is a `Nat`, so a large one is never cut down to a small one.
- `toU8`, `toU32`, `toU64`, `toI64`, `toNat` and `fromNat` keep the number or answer `OutOfRange`.

## Not in the compiler yet

A program can't use these types until the compiler knows them. It has to:

1. know the types `U8`, `U32`, `U64`, `I64` and lower them to `u8`, `u32`, `u64`, `i64`;
2. know the primitives. `integers.gh` uses 88, and each is the function of the same name in `integers.rt`:
   `u8CheckedAdd` is `<u8 as Fixed>::checked_add`. Conversions are `convert`: `u8ToI64` is `convert::<u8, i64>`,
   and `Nat` is `u64`;
3. turn the native `NumberError` and `Result` into the lowered ones;
4. read `integers.gh` as part of the standard library and put `integers.rt` in programs that use it;
5. decide how a literal gets a fixed-width type. Until then, `fromNat 200` answers a `Result`.

`check.sh` gives the checker stand-ins for the first two, so the library's types are checked today and its numbers are not.

Nothing here is proved: `integers.rt` is built without a proof and checked by running it.
