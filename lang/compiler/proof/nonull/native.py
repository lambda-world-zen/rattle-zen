"""Instantiate Gaucho's linked graph at each reachable concrete call type.

Only the proof model's term forms are constructed here. No source parser,
class resolution or optimization is run by the proof consumer.
"""
import hashlib
import json
import subprocess
from dataclasses import dataclass
from pathlib import Path

here = Path(__file__).resolve().parent
lang = here.parents[2]
NAT, TEXT, BOOL, UNIT = 'Nat', 'Text', 'Bool', 'Unit'
PRIMS = {'addNat': NAT, 'subNat': NAT, 'mulNat': NAT, 'ltNat': BOOL,
         'joinText': TEXT, 'showNat': TEXT,
         **{'eq' + t: BOOL for t in (NAT, TEXT, BOOL, UNIT)},
         **{'print' + t: UNIT for t in (NAT, TEXT, BOOL)}}
OPS = {'+': 'addNat', '-': 'subNat', '*': 'mulNat', '<': 'ltNat', '++': 'joinText'}


@dataclass
class Data:
    params: tuple
    ctors: dict


BOOLS = Data((), {'True': (), 'False': ()})


@dataclass
class Module:
    datas: dict
    classes: dict
    globals: dict

    def owner(self, tag):
        return next((k, d) for k, d in self.datas.items() if tag in d.ctors)


def fun(a, b, uses=()):
    return ('fn', a, b)


def parts(t):
    if isinstance(t, tuple) and t[0] == 'fn':
        return t[1:]


def spine(t):
    args = []
    while isinstance(t, tuple) and t[0] == 'app':
        args.append(t[2])
        t = t[1]
    return t, tuple(reversed(args))


def applied(t, args):
    for a in args:
        t = ('app', t, a)
    return t


def put(t, env):
    if isinstance(t, str):
        return t
    if t[0] == 'v':
        return env[tuple(t)]
    if t[0] not in ('fn', 'app'):
        raise ValueError(f'unresolved type {t}')
    return (t[0], put(t[1], env), put(t[2], env))


def bind(pattern, actual, env):
    if isinstance(pattern, list) and pattern[0] == 'v':
        if env.setdefault(tuple(pattern), actual) == actual:
            return
    elif isinstance(pattern, list) and isinstance(actual, tuple) and pattern[0] == actual[0]:
        bind(pattern[1], actual[1], env)
        bind(pattern[2], actual[2], env)
        return
    elif pattern == actual:
        return
    raise ValueError(f'incompatible linked signature {pattern} at {actual}')


@dataclass(eq=False)
class Local:
    name: str
    type: object


@dataclass
class Global:
    name: str


@dataclass
class Lit:
    value: object


@dataclass
class Lam:
    var: Local
    uses: object
    body: object


@dataclass
class Call:
    head: object
    argument: object


@dataclass
class Let:
    var: Local
    value: object
    body: object


@dataclass
class Make:
    ctor: str
    types: tuple
    fields: tuple


@dataclass
class Case:
    value: object
    arms: tuple
    default: object


@dataclass
class Prim:
    name: str
    args: tuple


def pairs(left, right):
    # The system Python on supported Macs predates zip(strict=True).
    if len(left) != len(right):
        raise ValueError('wrong number of arguments in native proof projection')
    return zip(left, right)


class Graph:
    def __init__(self, doc):
        if doc['format'] != 'gaucho-core-v1':
            raise ValueError('unknown Gaucho core version')
        self.functions = doc['functions']
        if self.functions[0]['name'] != 'main':
            raise ValueError('missing main')
        self.module = Module({BOOL: BOOLS}, {}, {})
        for name, params, variants in doc['data']:
            self.module.datas[name] = Data(tuple(map(tuple, params)), dict(variants))
        self.names = {}

    def global_(self, i, t):
        if not 0 <= i < len(self.functions):
            raise ValueError('bad linked target')
        if (i, t) in self.names:
            return Global(self.names[i, t])
        f = self.functions[i]
        name = 'main' if i == 0 else f'g{len(self.names)}_{i}'
        self.names[i, t] = name
        self.module.globals[name] = (t, None)
        env, scope = {}, {}
        bind(f['type'], t, env)
        # An error parameter may appear only in MonadError f e. Recover
        # it from the selected instance, including partial Result e.
        for given, selected in f['constraints']:
            instance = {}
            bind(selected[0], put(given[0], env), instance)
            for variable, typ in pairs(given[1:], selected[1:]):
                bind(variable, put(typ, instance), env)
        result = t
        params = f['params'] or ([-1] if i == 0 else [])
        for slot in params:
            arg, result = parts(result)
            scope[slot] = Local(str(slot), arg)
        body, actual = self.term(f['body'], env, scope)
        if actual != result:
            raise ValueError(f"{f['name']} returns {actual}, expected {result}")
        for slot in reversed(params):
            body = Lam(scope[slot], (), body)
        self.module.globals[name] = (t, body)
        return Global(name)

    def term(self, node, env, scope):
        index, hint, op, *xs = node
        def go(n):
            return self.term(n, env, scope)
        if op in ('let', 'seq'):
            slot, a, b = xs if op == 'let' else (None, *xs)
            value, ty = go(a)
            var = Local(str(slot), ty)
            body, result = self.term(b, env, {**scope, slot: var})
            return Let(var, value, body), result
        t = put(hint, env)
        if op in ('nat', 'text', 'unit'):
            return Lit(() if op == 'unit' else xs[0]), t
        if op == 'bool':
            return Make(str(xs[0]), (), ()), t
        if op == 'local':
            var = scope[xs[0]]
            return var, var.type
        if op == 'global':
            return self.global_(xs[0], t), t
        if op == 'lam':
            slot, body = xs
            var = Local(str(slot), parts(t)[0])
            return Lam(var, (), self.term(body, env, {**scope, slot: var})[0]), t
        if op == 'if':
            s, a, b = xs
            return Case(go(s)[0], (('True', (), go(a)[0]), ('False', (), go(b)[0])), None), t
        if op == 'op':
            sym, x, y = xs
            a, ty = go(x)
            name = 'eq' + ty if sym == '==' else OPS[sym]
            return Prim(name, (a, go(y)[0])), t
        if op == 'con':
            return Make(xs[0], spine(t)[1], ()), t
        if op == 'app':
            h, args = xs
            values = [go(x) for x in args]
            fields = tuple(x for x, _ in values)
            if h[2] == 'con':
                return Make(h[3], spine(t)[1], fields), t
            if h[2] == 'intrinsic':
                name = h[3]
                if name == 'print':
                    name += values[0][1]
                if name not in PRIMS:
                    raise ValueError(f'unmodelled primitive {name}')
                return Prim(name, fields), t
            head, ty = go(h)
            for value, at in values:
                arg, ty = parts(ty)
                if arg != at:
                    raise ValueError(f'argument at {index}: {at} instead of {arg}')
                head = Call(head, value)
            return head, ty
        if op == 'match':
            subject, branches, passthrough = xs
            if passthrough is not None:
                raise ValueError('fused Effect passthrough outside proof')
            value, ty = go(subject)
            owner, args = spine(ty)
            data = self.module.datas[owner]
            subst = dict(pairs(data.params, args))
            arms, default = [], None
            for tag, slots, b in branches:
                fields = [ty] if tag is None else [put(x, subst) for x in data.ctors[tag]]
                vs = tuple(Local(str(s), a) for s, a in pairs(slots, fields))
                nested = {**scope, **{s: v for s, v in zip(slots, vs) if s is not None}}
                body = self.term(b, env, nested)[0]
                if tag is None:
                    default = vs[0], body
                else:
                    arms.append((tag, vs, body))
            return Case(value, tuple(arms), default), t
        raise ValueError(f'unmodelled operation {op} at {index}')

    def read(self):
        self.global_(0, fun(UNIT, UNIT))
        return self.module


def export(exe, path):
    std = lang / 'std/typeclass'
    return subprocess.run([exe, std/'prelude.rz', std/'concurrent.rz', path],
                          capture_output=True, text=True, check=True)


def project(exe, path):
    raw = export(exe, path).stdout
    doc = json.loads(raw)
    module = Graph(doc).read()
    limits = {str(i): f['fusion_limit'] for i, f in enumerate(doc['functions'])
              if f['fusion_limit'] is not None}
    return module, dict(format=doc['format'], coreSha256=hashlib.sha256(raw.encode()).hexdigest(),
                        fusionLimits=limits)


def compile_(exe, path):
    return project(exe, path)[0]


def programs():
    std = lang / 'std/typeclass/examples'
    core = lang / 'compiler/core/examples'
    required = [lang / 'examples/hello.rz', std / 'generic.rz',
                *(core / (name + '.rz') for name in ('effect', 'loops', 'mixed', 'rose', 'steps')),
                here / 'programs/defaults.rz']
    return required + sorted({p for d in (std, core, here/'programs') for p in d.glob('*.rz')} - set(required))
