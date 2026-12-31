# Rattle Zen type classes

`prelude.rz` declares Functor, Applicative, Monad and MonadError once, over type constructors of kind
`Type -> Type`. It also gives instances for Option, Result e and Effect e, and generic helpers that work in any monad
(`liftA2`, `andThen`, `join`, `orElse`). `lang/compiler/hkt/rzc.py` checks kinds first, then types and instances. It
specialises every generic call for its types and lowers the program to plain Rattle.

    python3 lang/compiler/hkt/rzc.py run lang/std/typeclass/examples/generic.rz

- **examples/generic.rz** runs one generic program against Option, Result, Effect and a List defined in the program
  itself, with no compiler change. `generic.out` is its exact output.
- **refused/** holds 17 programs that must not compile, each with the message it must give: an instance at the wrong
  kind, a missing or duplicate instance, a missing superclass or method, an ambiguous call, a `map` of the wrong type,
  a match without its `None` case, `null`, and print without Console.
- **proof/** proves 24 laws with Rattle's prover, of the instances as written here: identity and composition, applicative
  identity and homomorphism, monad left and right identity and associativity, ap agreeing with bind, effect order, and
  recover after raise and after pure. `proof/specs/Lib.antt` is generated from `prelude.rz` by
  the native Gaucho checker and `lang-bench/native-laws/model.rs`. The generated comment retains the
  original generator name for byte comparison. The translator is trusted. The check refuses a stale copy. Four instances that type-check but break a law are
  each refused by the prover.

Checks: `lang/compiler/hkt/check.sh` (refusals and exact output, x86 or Apple silicon) and
`sudo -n lang/std/typeclass/proof/check.sh` (the laws, Linux with the official prover).

Limits: Effect here is a suspended computation with a typed error. Its laws are stated of what it gives when run. The
worker pool and scheduler are outside this proof. Builds use `--unproved`: the laws are proved of the
model the compiler writes, not of the generated Rattle code. Instances have no contexts yet (no `instance Show a =>
Show (List a)`), and only the first class parameter chooses an instance.
