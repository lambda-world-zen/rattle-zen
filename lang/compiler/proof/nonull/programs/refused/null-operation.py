"""An operation outside the closed list, one that hands out a bare zero address. The model has only the closed list
of ir.PRIMS, so the translator refuses it."""
from native import BOOLS, UNIT, Lam, Local, Module, Prim, fun

REFUSED = 'the operation nullPointer is not in the model'


def core():
    u = Local('unit', UNIT)
    body = Lam(u, frozenset(['Console']), Prim('printNat', (Prim('nullPointer', ()),)))
    return Module({'Bool': BOOLS}, {}, {'main': (fun(UNIT, UNIT, {'Console'}), body)})
