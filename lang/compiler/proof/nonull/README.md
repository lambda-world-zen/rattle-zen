# No null in the typed core

Gaucho's sequential core has a non-null preservation proof in Rattle (Miguel #6002).

    sudo -n lang/compiler/proof/nonull/check.sh

## What is proved

`specs/Lib.antt` models the core after specialisation:
- the types: Nat, Text, Bool, Unit, functions and declared data types;
- the terms: variable, global, literals, lambda, call, let, constructor, match with arms and a default, and the 13
  primitives;
- the typing rules;
- the values, including a `vnull` that no rule gives a type;
- evaluation, with fuel, so that every program has a meaning, including programs that loop.

`proofs/Preservation.antt` proves, for every program, environment and amount of fuel:

- `preservation`: if every global's body has its type, the environment has the types of the context, and `e` has
  type `t`, then whatever `e` evaluates to has type `t`. `preservation-all` does the same for argument lists.
- `never-null`: so a well-typed program never evaluates to null.
- `typed-not-null`: no value of any type is null.
- `inv-dat` and `option-elim`: a value of a data type is one of its constructors, with fields of that constructor's
  types. Where `Option t` is declared as `None | Some t`, a value of it is `None`, or `Some` of a value of `t`.
- `apply-ok`: each of the 13 primitives gives a value of its result type. Matching (`select-ok`, `branch-ok`) runs
  the arm of the value's constructor, or the default given the value itself.

No axiom is used. `approved/guarantees.txt` fixes the statements: a weaker statement proves as easily as a strong one.

## False controls

`check.sh` changes the model in five ways that would hand out null. Each copy must be refused, at the line of the proof
named for it:
- `showNat` returns null;
- a match gives its default null instead of the value;
- a constructor stores a null field;
- a Boolean branch returns null;
- the value typing lets null have any type.

## From Gaucho to the model

Build the exporter with `bash export.sh /tmp/gaucho-export` from this directory.
It uses the native whole-program checker, capture pass, linker and shared Effect
rewrites. Its JSON format is `gaucho-core-v1`. A function records its dictionary
IDs, constraints, arguments, type and linked expression tree. Each node starts
with its arena index, type hint before fusion and operation. A fusion limit
records where the exporter retained a linked body that native code generation
cannot yet optimise. A proof for that body says nothing about whether it builds.

The standalone Linux check compares freshly exported cores with the eight
reviewed hashes. A changed core needs a new review. It also checks the forms
and primitive names and requires the concurrent example to fail export for Io.

The December 31 review changed five input hashes. The concurrent library
and the Rust exporter gained five fiber operations, and the compiler lost
support for launching outside programs. The Mac and Linux exports matched
for all eight programs. The translated terms were byte-for-byte identical to
the previous translations. Rattle accepted all eight proofs again.

For a score run, the Gaucho translator instantiates reachable definitions at
concrete call types and generates fresh proof obligations. Linux checks the
exports and runs Rattle on those obligations. The evidence runner requires hello, generic,
effect, loops, mixed, rose, steps and defaults. The prover must reject a
missing field. The translator must reject a null literal and a null operation.

## Trusted boundary

The native front end, capture analysis, dictionary resolution, rewrites,
JSON export and Gaucho projection are trusted. The prover checks typing and
non-null evaluation of the translated terms. It does not establish equivalence
to source, to the separate small-program path for hello, or to emitted code.
Printing returns Unit in this model. Abilities, actual Io operations, worker
scheduling, value representation, the back end and host isolation are outside
the theorem. A separate suspension model can cover payload transitions only.
