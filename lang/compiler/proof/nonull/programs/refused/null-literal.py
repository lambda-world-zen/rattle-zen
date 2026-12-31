"""A literal that is no value at all: main prints a Nat whose literal is Python's None, as a pass that lost a value
would leave it. The model has no term for it, so the translator refuses before the prover is asked."""
from native import BOOLS, UNIT, Lam, Lit, Local, Module, Prim, fun

REFUSED = 'None is not a value of the model'


def core():
    u = Local('unit', UNIT)
    body = Lam(u, frozenset(['Console']), Prim('printNat', (Lit(None),)))
    return Module({'Bool': BOOLS}, {}, {'main': (fun(UNIT, UNIT, {'Console'}), body)})
