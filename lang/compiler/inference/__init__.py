"""First-order ML unification over types and kinds, including constructor variables.

Use the same Var object for every occurrence of a binder. Names are diagnostic
labels only. Elaborate applications with apply(), then unify the resulting
types. Pass the solved environment to generalize at a pure let binding.
"""
from __future__ import annotations
from dataclasses import dataclass
from typing import Union


class InferenceError(ValueError):
    pass


@dataclass(frozen=True, eq=False)
class Meta:
    name: str


@dataclass(frozen=True)
class Star:
    pass


@dataclass(frozen=True)
class Arrow:
    domain: Kind
    codomain: Kind


Kind = Union[Star, Arrow, Meta]
TYPE = Star()


@dataclass(frozen=True, eq=False)
class Var:
    name: str
    kind: Kind = TYPE


@dataclass(frozen=True)
class Con:
    name: str
    kind: Kind = TYPE


@dataclass(frozen=True)
class App:
    head: Type
    argument: Type


Type = Union[Var, Con, App]


def free(term):
    if isinstance(term, (Var, Meta)):
        return frozenset([term])
    if isinstance(term, Arrow):
        return free(term.domain) | free(term.codomain)
    if isinstance(term, App):
        return free(term.head) | free(term.argument)
    return frozenset()


def replace(term, bindings):
    if isinstance(term, Arrow):
        return Arrow(replace(term.domain, bindings), replace(term.codomain, bindings))
    if isinstance(term, App):
        return App(replace(term.head, bindings), replace(term.argument, bindings))
    return bindings.get(term, term)


def _solve(equations, variable, pair):
    """Eliminate one unknown at a time. The returned substitution is idempotent."""
    solved = {}
    pending = list(equations)
    while pending:
        a, b = (replace(t, solved) for t in pending.pop())
        if a == b:
            continue
        if isinstance(b, variable):
            a, b = b, a
        if isinstance(a, variable):
            if a in free(b):
                raise InferenceError(f'infinite type or kind for {a.name}')
            solved = {key: replace(value, {a: b}) for key, value in solved.items()}
            solved[a] = b
        elif isinstance(a, pair) and isinstance(b, pair):
            if pair is App:
                pending.extend([(a.head, b.head), (a.argument, b.argument)])
            else:
                pending.extend([(a.domain, b.domain), (a.codomain, b.codomain)])
        else:
            raise InferenceError(f'cannot unify {a!r} with {b!r}')
    return solved


def _kind(t, equations):
    if isinstance(t, (Var, Con)):
        return t.kind
    if isinstance(t, App):
        result = Meta('result')
        equations.append((_kind(t.head, equations), Arrow(_kind(t.argument, equations), result)))
        return result
    raise InferenceError('expected a type')


@dataclass(frozen=True)
class Solution:
    types: tuple
    kinds: tuple

    def resolve(self, t):
        return replace(t, dict(self.types))

    def kind(self, t):
        equations = []
        result = _kind(self.resolve(t), equations)
        solved = _solve(list(self.kinds) + equations, Meta, Arrow)
        return replace(result, solved)


def unify(*equations, previous=Solution((), ())):
    """Return a new solution. Always check kinds, even on reflexive equations."""
    kinds = list(previous.kinds)
    for a, b in equations:
        kinds.append((_kind(a, kinds), _kind(b, kinds)))
    ks = _solve(kinds, Meta, Arrow)
    ts = _solve(list(previous.types) + list(equations), Var, App)
    return Solution(tuple(ts.items()), tuple(ks.items()))


def apply(head, *args):
    for arg in args:
        head = App(head, arg)
    Solution((), ()).kind(head)
    return head


@dataclass(frozen=True)
class Scheme:
    quantified: frozenset
    body: Type

    def instantiate(self):
        return replace(self.body, {v: Var(v.name, k) for v, k in self.quantified})


def generalize(t, environment, solution):
    """Quantify only local type variables. Resolve kinds before generalization."""
    solution.kind(t)
    body = solution.resolve(t)
    local = free(body)
    for scheme in environment:
        bound = {v for v, _ in scheme.quantified}
        for v in free(scheme.body) - bound:
            local -= free(solution.resolve(v))
    variables = frozenset((v, solution.kind(v)) for v in local)
    if any(free(k) for _, k in variables):
        raise InferenceError('ambiguous kind at let binding')
    return Scheme(variables, body)
