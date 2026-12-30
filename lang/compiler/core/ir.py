"""The typed core of Rattle Zen: a small explicit language, and the checker that every pass must satisfy.

Types and kinds are those of compiler/inference. The core adds polymorphic types and functions that say which
ability they use. Every binder carries its type, every polymorphic use names its types, and a class instance is an
ordinary record passed as an argument. So a term's type can be read off without inference, and this checker shares
no code with the inference that produced it.

What has no form here cannot be written by any later pass: null, an uninitialised value, a raw pointer, a cast,
foreign code or a match with a missing case.
"""
from __future__ import annotations
from dataclasses import dataclass
from compiler.inference import TYPE, App, Arrow, Con, Var


class Broken(Exception):
    """A pass produced ill-typed core: always a compiler bug, never the user's."""


# ---------------------------------------------------------------- types

@dataclass(frozen=True)
class Forall:
    var: Var
    body: object


NAT, TEXT, BOOL, UNIT = Con('Nat'), Con('Text'), Con('Bool'), Con('Unit')
_FUN = Arrow(TYPE, Arrow(TYPE, TYPE))
PURE = frozenset()


def fun(a, b, uses=PURE):
    return App(App(Con('->' + ','.join(sorted(uses)), _FUN), a), b)


def parts(t):
    """(argument, result, abilities) of a function type, or None."""
    if isinstance(t, App) and isinstance(t.head, App) and isinstance(t.head.head, Con) and t.head.head.name[:2] == '->':
        return t.head.argument, t.argument, frozenset(filter(None, t.head.head.name[2:].split(',')))


def spine(t):
    """The head of a type application and its arguments."""
    args = []
    while isinstance(t, App):
        args.append(t.argument)
        t = t.head
    return t, tuple(reversed(args))


def applied(head, args):
    for a in args:
        head = App(head, a)
    return head


def put(t, env):
    """Replace type variables. Variables are compared by identity, so nothing can be captured."""
    if isinstance(t, Var):
        return env.get(t, t)
    if isinstance(t, App):
        return App(put(t.head, env), put(t.argument, env))
    if isinstance(t, Forall):
        return Forall(t.var, put(t.body, env))
    return t


def equal(a, b):
    if isinstance(a, Forall) and isinstance(b, Forall):
        return a.var.kind == b.var.kind and equal(a.body, put(b.body, {b.var: a.var}))
    if isinstance(a, App) and isinstance(b, App):
        return equal(a.head, b.head) and equal(a.argument, b.argument)
    return a == b


def show(t, top=True):
    f = parts(t)
    if f:
        uses = '{' + ', '.join(sorted(f[2])) + '}' if f[2] else ''
        s = f'{show(f[0], not parts(f[0]))} ->{uses} {show(f[1])}'
    elif isinstance(t, App):
        s = f'{show(t.head)} {show(t.argument, False)}'
    elif isinstance(t, Forall):
        s = f'forall {t.var.name}. {show(t.body)}'
    else:
        return t.name
    return s if top else f'({s})'


# ---------------------------------------------------------------- terms

@dataclass(frozen=True, eq=False)
class Local:
    name: str
    type: object


@dataclass(frozen=True)
class Global:
    name: str


@dataclass(frozen=True)
class Lit:
    value: object       # int is Nat, str is Text, () is Unit; True and False are constructors


@dataclass(frozen=True)
class Lam:
    var: Local
    uses: frozenset     # abilities the body may use
    body: object


@dataclass(frozen=True)
class Call:
    head: object
    argument: object


@dataclass(frozen=True)
class TypeLam:
    var: Var
    body: object


@dataclass(frozen=True)
class TypeCall:
    head: object
    type: object


@dataclass(frozen=True)
class Let:
    var: Local
    value: object
    body: object


@dataclass(frozen=True)
class Make:
    """A constructor with its type arguments and all its fields."""
    ctor: str
    types: tuple
    fields: tuple


@dataclass(frozen=True)
class Case:
    """Every constructor once, or some of them and a default that binds the whole value."""
    value: object
    arms: tuple         # (constructor, locals, body)
    default: object     # (local, body) or None


@dataclass(frozen=True)
class Prim:
    name: str
    args: tuple


@dataclass(frozen=True)
class Record:
    """A class instance: its superclass instances and methods, in the order the class lists them."""
    cls: str
    types: tuple
    members: tuple


@dataclass(frozen=True)
class Select:
    value: object
    member: str


# The closed list of operations the back end supplies. Adding one means adding its meaning to the proofs.
PRIMS = {
    'addNat': ((NAT, NAT), NAT, PURE), 'subNat': ((NAT, NAT), NAT, PURE), 'mulNat': ((NAT, NAT), NAT, PURE),
    'ltNat': ((NAT, NAT), BOOL, PURE), 'joinText': ((TEXT, TEXT), TEXT, PURE), 'showNat': ((NAT,), TEXT, PURE),
    **{'eq' + t.name: ((t, t), BOOL, PURE) for t in (NAT, TEXT, BOOL, UNIT)},
    **{'print' + t.name: ((t,), UNIT, frozenset(['Console'])) for t in (NAT, TEXT, BOOL)},
}


@dataclass(frozen=True)
class Data:
    params: tuple
    ctors: dict         # constructor -> field types


@dataclass(frozen=True)
class Class:
    params: tuple
    members: dict       # 'super Name' or method -> type


@dataclass
class Module:
    datas: dict
    classes: dict
    globals: dict       # name -> (type, term)

    def owner(self, ctor):
        for name, d in self.datas.items():
            if ctor in d.ctors:
                return name, d
        raise Broken(f'unknown constructor {ctor}')

    def con(self, name):
        """The type constructor of a data type or a class, with its kind."""
        kind = TYPE
        for p in reversed((self.datas.get(name) or self.classes[name]).params):
            kind = Arrow(p.kind, kind)
        return Con(name, kind)


BOOLS = Data((), {'True': (), 'False': ()})


# ---------------------------------------------------------------- the checker

class Checker:
    """check() accepts a module or raises Broken with the definition it was in.

    mono: the module has been specialised, so no polymorphism and no class record may remain.
    """

    def __init__(self, module, mono=False):
        self.m, self.mono = module, mono

    def check(self):
        for name, d in self.m.datas.items():
            for ctor, fields in d.ctors.items():
                for f in fields:
                    self.star(f, frozenset(d.params), f'{name}.{ctor}')
        for name, c in self.m.classes.items():
            for member, t in c.members.items():
                self.star(t, frozenset(c.params), f'{name}.{member}')
        for name, (t, term) in self.m.globals.items():
            self.at = name
            self.star(t, frozenset(), name)
            got, uses = self.term(term, frozenset(), frozenset())
            if uses:
                self.no(f'uses {", ".join(sorted(uses))} before it is called')
            self.need(t, got)
        if 'main' not in self.m.globals:
            raise Broken('no main')

    def no(self, why):
        raise Broken(f'{self.at}: {why}')

    def need(self, want, got):
        if not equal(want, got):
            self.no(f'expected {show(want)}, found {show(got)}')

    def kind(self, t, scope):
        if isinstance(t, Var):
            if t not in scope:
                self.no(f'type variable {t.name} is not in scope')
            return t.kind
        if isinstance(t, Con):
            known = self.m.con(t.name).kind if t.name in self.m.datas or t.name in self.m.classes else \
                _FUN if t.name in ('->', '->Console') else TYPE if t in (NAT, TEXT, UNIT) else None
            if known is None or known != t.kind:
                self.no(f'type {t.name} is unknown or has the wrong kind')
            return known
        if isinstance(t, App):
            head = self.kind(t.head, scope)
            if not isinstance(head, Arrow) or head.domain != self.kind(t.argument, scope):
                self.no(f'{show(t.head)} cannot be applied to {show(t.argument)}')
            return head.codomain
        if isinstance(t, Forall) and not self.mono:
            self.star(t.body, scope | {t.var})
            return TYPE
        self.no(f'not a type here: {t!r}')

    def star(self, t, scope, at=None):
        self.at = at or self.at
        if self.kind(t, scope) != TYPE:
            self.no(f'{show(t)} is not a type of values')

    def types(self, params, types, scope):
        if len(params) != len(types) or any(p.kind != self.kind(t, scope) for p, t in zip(params, types)):
            self.no('wrong type arguments')
        return dict(zip(params, types))

    def fields(self, types, terms, tv, scope, env):
        if len(types) != len(terms):
            self.no(f'{len(types)} values expected, {len(terms)} given')
        uses = PURE
        for t, e in zip(types, terms):
            got, u = self.term(e, tv, scope)
            self.need(put(t, env), got)
            uses |= u
        return uses

    def term(self, e, tv, scope):
        """The type of e and the abilities evaluating it uses. tv and scope hold what is bound here."""
        if isinstance(e, Local):
            if e not in scope:
                self.no(f'{e.name} is used outside its scope')
            return e.type, PURE
        if isinstance(e, Global):
            if e.name not in self.m.globals:
                self.no(f'unknown definition {e.name}')
            return self.m.globals[e.name][0], PURE
        if isinstance(e, Lit):
            known = {int: NAT, str: TEXT, tuple: UNIT}.get(type(e.value))
            if known is None or (known is NAT and not 0 <= e.value < 2 ** 64) or (known is UNIT and e.value != ()):
                self.no(f'{e.value!r} is not a value of the language')
            return known, PURE
        if isinstance(e, Lam):
            self.star(e.var.type, tv)
            body, uses = self.term(e.body, tv, scope | {e.var})
            if not uses <= e.uses:
                self.no(f'a function hides that it uses {", ".join(sorted(uses - e.uses))}')
            return fun(e.var.type, body, e.uses), PURE
        if isinstance(e, Call):
            f, before = self.term(e.head, tv, scope)
            shape = parts(f)
            if not shape:
                self.no(f'{show(f)} is called but is not a function')
            a, during = self.term(e.argument, tv, scope)
            self.need(shape[0], a)
            return shape[1], before | during | shape[2]
        if isinstance(e, Let):
            t, before = self.term(e.value, tv, scope)
            self.need(e.var.type, t)
            body, after = self.term(e.body, tv, scope | {e.var})
            return body, before | after
        if isinstance(e, Make):
            name, d = self.m.owner(e.ctor)
            env = self.types(d.params, e.types, tv)
            return applied(self.m.con(name), e.types), self.fields(d.ctors[e.ctor], e.fields, tv, scope, env)
        if isinstance(e, Case):
            return self.case(e, tv, scope)
        if isinstance(e, Prim):
            if e.name not in PRIMS:
                self.no(f'unknown operation {e.name}')
            takes, gives, uses = PRIMS[e.name]
            return gives, uses | self.fields(takes, e.args, tv, scope, {})
        if self.mono:
            self.no(f'{type(e).__name__} is left after specialisation')
        if isinstance(e, TypeLam):
            body, uses = self.term(e.body, tv | {e.var}, scope)
            if uses:
                self.no('a polymorphic value uses an ability')
            return Forall(e.var, body), PURE
        if isinstance(e, TypeCall):
            t, uses = self.term(e.head, tv, scope)
            if not isinstance(t, Forall):
                self.no(f'{show(t)} takes no type')
            return put(t.body, self.types((t.var,), (e.type,), tv)), uses
        if isinstance(e, Record):
            c = self.m.classes[e.cls]
            env = self.types(c.params, e.types, tv)
            return applied(self.m.con(e.cls), e.types), self.fields(tuple(c.members.values()), e.members, tv, scope, env)
        if isinstance(e, Select):
            t, uses = self.term(e.value, tv, scope)
            head, args = spine(t)
            c = self.m.classes.get(getattr(head, 'name', None))
            if not c or e.member not in c.members:
                self.no(f'{show(t)} has no member {e.member}')
            return put(c.members[e.member], dict(zip(c.params, args))), uses
        self.no(f'not core: {e!r}')

    def case(self, e, tv, scope):
        t, uses = self.term(e.value, tv, scope)
        head, args = spine(t)
        d = self.m.datas.get(getattr(head, 'name', None))
        if not d and (e.arms or not e.default):
            self.no(f'{show(t)} has no constructors to match')
        env = dict(zip(d.params, args)) if d else {}
        seen, result = [], None
        for ctor, vars_, body in e.arms:
            if ctor not in d.ctors or ctor in seen:
                self.no(f'constructor {ctor} does not belong in this match')
            seen.append(ctor)
            if len(vars_) != len(d.ctors[ctor]):
                self.no(f'wrong number of names for {ctor}')
            for v, f in zip(vars_, d.ctors[ctor]):
                self.need(put(f, env), v.type)
            result, uses = self.arm(body, tv, scope | set(vars_), result, uses)
        if e.default:
            self.need(t, e.default[0].type)
            result, uses = self.arm(e.default[1], tv, scope | {e.default[0]}, result, uses)
        elif set(seen) != set(d.ctors):
            self.no(f'a match leaves out {", ".join(c for c in d.ctors if c not in seen)}')
        return result, uses

    def arm(self, body, tv, scope, result, uses):
        t, u = self.term(body, tv, scope)
        if result is not None:
            self.need(result, t)
        return t, uses | u


# ---------------------------------------------------------------- reading it

def text(e, pad=''):
    """Core as text, for `main.py core`."""
    more = pad + '  '
    if isinstance(e, (Local, Global)):
        return e.name if ' ' not in e.name else f'<{e.name}>'
    if isinstance(e, Lit):
        return '()' if e.value == () else '"' + e.value.replace('\n', '\\n') + '"' if isinstance(e.value, str) else str(e.value)
    if isinstance(e, Lam):
        return f'\\({e.var.name} : {show(e.var.type)}) ->{"{" + ", ".join(sorted(e.uses)) + "}" if e.uses else ""} {text(e.body, pad)}'
    if isinstance(e, TypeLam):
        return f'/\\{e.var.name}. {text(e.body, pad)}'
    if isinstance(e, Let):
        return f'\n{pad}let {e.var.name} : {show(e.var.type)} = {text(e.value, more)}\n{pad}{text(e.body, pad).lstrip()}'
    if isinstance(e, Case):
        arms = [(' '.join([c] + [v.name for v in vs]), b) for c, vs, b in e.arms]
        arms += [(e.default[0].name, e.default[1])] if e.default else []
        return f'match {text(e.value, more)} with' + ''.join(f'\n{more}| {p} -> {text(b, more + "  ")}' for p, b in arms)
    if isinstance(e, Select):
        return f'{text(e.value, pad)}.{e.member.replace(" ", "_")}'
    if isinstance(e, TypeCall):
        return f'{text(e.head, pad)} @{show(e.type, False)}'
    if isinstance(e, Call):
        head, args = text(e.head, pad), [e.argument]
    elif isinstance(e, Prim):
        head, args = e.name, e.args
    else:
        head = getattr(e, 'ctor', None) or e.cls
        head, args = ' '.join([head] + [f'@{show(t, False)}' for t in e.types]), getattr(e, 'fields', None) or getattr(e, 'members', ())
    wrap = lambda a: text(a, pad) if isinstance(a, (Local, Global, Lit)) or getattr(a, 'fields', 0) == () else f'({text(a, pad)})'
    return ' '.join([f'({head})' if isinstance(e, Call) and isinstance(e.head, (Lam, Case, Let)) else head] + [wrap(a) for a in args])


def dump(m):
    return '\n\n'.join(f'{text(Global(n))} : {show(t)}\n{text(Global(n))} = {text(e, "  ").strip()}' for n, (t, e) in m.globals.items())
