"""A constructor built with its field left out, the null of record languages: Box takes a Nat, main makes a Box with
nothing in it and prints what the match finds there. The translation is faithful, so the prover must refuse the
typing of main, the first definition."""
from native import BOOLS, NAT, UNIT, Case, Data, Lam, Local, Make, Module, Prim, fun

REFUSED = ('has0 = ', 'expected type `⊥`')


def core():
    u, n = Local('unit', UNIT), Local('n', NAT)
    empty = Make('Box', (), ())
    body = Lam(u, frozenset(['Console']), Prim('printNat', (Case(empty, (('Box', (n,), n),), None),)))
    return Module({'Bool': BOOLS, 'Box': Data((), {'Box': (NAT,)})}, {}, {'main': (fun(UNIT, UNIT, {'Console'}), body)})
