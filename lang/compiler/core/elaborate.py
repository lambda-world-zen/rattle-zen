"""From the type-class compiler's checked program to the typed core.

Every implicit decision becomes visible: the types a polymorphic definition is used at, the instance behind every
class constraint, and the abilities of every function. A program that inference accepts but the core cannot
express is refused here with its line, before any other pass runs.
"""
from compiler.hkt import rzc
from compiler.inference import TYPE, App, Arrow, Con, Var
from .ir import (BOOL, BOOLS, NAT, PURE, TEXT, UNIT, Call, Case, Class, Data, Forall, Global, Lam, Let, Lit, Local,
                 Make, Module, Prim, Record, Select, TypeCall, TypeLam, applied, equal, fun, parts, put, show, spine)

Refused = rzc.Refused
OPS = {'+': 'addNat', '-': 'subNat', '*': 'mulNat', '<': 'ltNat', '++': 'joinText'}


def kind(k):
    k = rzc.kprune(k)
    return Arrow(kind(k.a), kind(k.b)) if isinstance(k, rzc.KArr) else TYPE


def match(pattern, t, env):
    """Bind the variables of pattern that are keys of env (None while unknown) so that it equals t."""
    if isinstance(pattern, Var) and pattern in env:
        if env[pattern] is None:
            env[pattern] = t
        return equal(env[pattern], t)
    if isinstance(pattern, App) and isinstance(t, App):
        return match(pattern.head, t.head, env) and match(pattern.argument, t.argument, env)
    if isinstance(pattern, Con) and isinstance(t, Con) and pattern.name[:2] == t.name[:2] == '->':
        return True     # abilities are not in the inferred types; the checker compares them afterwards
    return pattern == t


class Elaborate:
    def __init__(self, prog, decls):
        self.p, self.vars = prog, {}
        self.m = Module({'Bool': BOOLS}, {}, {})
        for name, (params, ctors) in prog.datas.items():
            self.m.datas[name] = Data(tuple(self.var(p) for p in params), {c: () for c in ctors})
        for name, c in prog.classes.items():
            self.m.classes[name] = Class(tuple(self.var(r) for r in c['rigids']), {})
        for name, (params, ctors) in prog.datas.items():
            self.m.datas[name].ctors.update({c: tuple(self.type(f) for f in fields) for c, (fields, _) in ctors.items()})
        for name, c in prog.classes.items():
            members, params = self.m.classes[name].members, self.m.classes[name].params
            for s in c['supers']:
                members['super ' + s] = applied(self.m.con(s), params[:len(self.m.classes[s].params)])
            for method, s in c['methods'].items():
                if s.ability:
                    raise Refused(c['where'], f'{name}.{method}: a class method cannot use an ability yet')
                members[method] = self.scheme(s.rigids, s.given[1:], self.type(s.ty))
        written = {d.name: d.scheme for d in decls if d.tag == 'sig'}
        self.sigs = {}
        for name, s in prog.sigs.items():
            names = {r.name: self.var(r) for r in s.rigids}
            self.sigs[name] = s, self.written(written[name][1], names)
        # signatures first: definitions may refer to each other in any order
        jobs = []
        for name in prog.order:
            s, t = self.sigs[name]
            jobs.append((name, prog.defs[name], s.rigids, s.given, t, name == 'main'))
        for (cls, head), inst in prog.instances.items():
            env = dict(zip(self.m.classes[cls].params, (self.type(a) for a in inst['args'])))
            for method, (d, s) in inst['members'].items():
                own = prog.classes[cls]['methods'][method]
                given = [(c, [rzc.subst(a, dict(zip(prog.classes[cls]['rigids'], inst['args']))) for a in args], w)
                         for c, args, w in own.given[1:]]
                jobs.append((f'{cls} {head}.{method}', d, inst['rigids'] + own.rigids, given,
                             put(self.type(own.ty), env), False))
            self.record(cls, head, inst)
        for name, d, rigids, given, t, main in jobs:
            self.m.globals[name] = self.scheme(rigids, given, t), None
        for job in jobs:
            self.define(*job)

    # types
    def var(self, rigid):
        if rigid not in self.vars:
            self.vars[rigid] = Var(rigid.name, kind(rigid.kind))
        return self.vars[rigid]

    def type(self, t):
        t = rzc.prune(t)
        if isinstance(t, rzc.TCon):
            return self.m.con(t.name) if t.name in self.m.datas else Con(t.name)
        if isinstance(t, rzc.TRigid):
            return self.var(t)
        if isinstance(t, rzc.TApp):
            return App(self.type(t.f), self.type(t.a))
        if isinstance(t, rzc.TFun):
            return fun(self.type(t.a), self.type(t.b))
        return UNIT         # nothing depends on this type, as in `None` matched only for None

    def written(self, syn, names):
        """A type as the signature wrote it, abilities included."""
        if syn[0] == 'fun':
            if syn[3] not in (None, 'Console'):
                raise Refused(syn[4], f'unknown ability {syn[3]}')
            return fun(self.written(syn[1], names), self.written(syn[2], names), frozenset([syn[3]] if syn[3] else []))
        if syn[0] == 'app':
            return App(self.written(syn[1], names), self.written(syn[2], names))
        return names[syn[1]] if syn[0] == 'var' else self.type(rzc.TCon(syn[1]))

    def constraint(self, c, args):
        return applied(self.m.con(c), [self.type(a) for a in args])

    def scheme(self, rigids, given, t):
        for c, args, _ in reversed(given):
            t = fun(self.constraint(c, args), t)
        for r in reversed(rigids):
            t = Forall(self.var(r), t)
        return t

    # definitions
    def define(self, name, d, rigids, given, t, main):
        self.given = []
        dicts = []
        for c, args, _ in given:
            v = Local('given' + c, self.constraint(c, args))
            dicts.append(v)
            self.given.append((c, [self.type(a) for a in args], v))
        for c, args, v in self.given:       # grows while it is read: superclasses of superclasses
            for s in self.p.classes[c]['supers']:
                self.given.append((s, args[:len(self.m.classes[s].params)], Select(v, 'super ' + s)))
        params, scope = [], {}
        names = d.params or ([('unit', d.where)] if main else [])
        for p, _ in names:
            a, t, uses = parts(t)
            v = Local(p, a)
            params.append((v, uses))
            if d.params:
                scope[p] = v
        body, got, uses = self.term(d.body, scope, t)
        body = self.fit(body, got, t, d.body.where)
        for i, (v, may) in enumerate(reversed(params)):
            if not uses <= may:
                raise Refused(d.where, f'{name} uses {", ".join(sorted(uses - may))}: write it on the arrow that runs the body')
            body, uses = Lam(v, may, body), PURE
        if uses:
            raise Refused(d.where, f'{name} uses {", ".join(sorted(uses))} without being called')
        for v in reversed(dicts):
            body = Lam(v, PURE, body)
        for r in reversed(rigids):
            body = TypeLam(self.var(r), body)
        self.m.globals[name] = self.m.globals[name][0], body

    def record(self, cls, head, inst):
        rigids = [self.var(r) for r in inst['rigids']]
        args = tuple(self.type(a) for a in inst['args'])
        self.given = []
        members = []
        for m in self.m.classes[cls].members:
            if m.startswith('super '):
                members.append(self.instance(m[6:], args[0], inst['where'])[1])
            else:
                e = Global(f'{cls} {head}.{m}')
                for r in rigids:
                    e = TypeCall(e, r)
                members.append(e)
        t, e = applied(self.m.con(cls), args), Record(cls, args, tuple(members))
        for r in reversed(rigids):
            t, e = Forall(r, t), TypeLam(r, e)
        self.m.globals[f'{cls} {head}'] = t, e

    def instance(self, cls, t, where):
        """The class arguments that t decides, and the record for them."""
        for c, args, e in self.given:
            if c == cls and equal(args[0], t):
                return args, e
        head = spine(t)[0]
        inst = self.p.instances.get((cls, head.name)) if isinstance(head, Con) else None
        env = {self.var(r): None for r in inst['rigids']} if inst else {}
        if not inst or not match(self.type(inst['args'][0]), t, env):
            raise Refused(where, f'no instance {cls} {show(t, False)}')
        env = {v: a or UNIT for v, a in env.items()}
        e = Global(f'{cls} {head.name}')
        for v in env.values():
            e = TypeCall(e, v)
        return [put(self.type(a), env) for a in inst['args']], e

    def use(self, e, t, rigids, given, inferred, where, env=None):
        """Apply a polymorphic term to its types and instances. t is its type under the quantifiers."""
        env = {**(env or {}), **{self.var(r): None for r in rigids}}
        match(t, inferred, env)
        known = []
        for c, args, _ in given:
            args = [self.type(a) for a in args]
            first = put(args[0], {k: v for k, v in env.items() if v is not None})
            full, record = self.instance(c, first, where)
            for a, b in zip(args, full):
                match(a, b, env)
            known.append(record)
        env = {k: UNIT if v is None else v for k, v in env.items()}
        for r in rigids:
            e = TypeCall(e, env[self.var(r)])
        for record in known:
            e = Call(e, record)
        return e, put(t, env), PURE

    # terms: each returns the core term, its type and the abilities it uses
    def fit(self, e, got, want, where):
        """Give e the type want, which may differ only by allowing abilities that e does not use."""
        if equal(got, want):
            return e
        a, b = parts(got), parts(want)
        if not a or not b or not a[2] <= b[2]:
            hidden = a and b and a[2] - b[2]
            raise Refused(where, f'this function uses {", ".join(sorted(hidden))}, but {show(want)} does not say so' if hidden
                          else f'expected {show(want)}, found {show(got)}')
        if isinstance(e, Lam) and equal(e.var.type, b[0]):
            return Lam(e.var, b[2], self.fit(e.body, a[1], b[1], where))
        f, x = Local('f', got), Local('x', b[0])
        return Let(f, e, Lam(x, b[2], self.fit(Call(f, self.fit(x, b[0], a[0], where)), a[1], b[1], where)))

    def args(self, e, t, uses, args, scope):
        for a in args:
            takes, gives, runs = parts(t)
            x, got, before = self.term(a, scope, takes)
            e, t, uses = Call(e, self.fit(x, got, takes, a.where)), gives, uses | before | runs
        return e, t, uses

    def term(self, e, scope, want=None):
        t = e.tag
        if t in ('nat', 'text', 'unit'):
            v = () if t == 'unit' else e.value
            return Lit(v), {'nat': NAT, 'text': TEXT, 'unit': UNIT}[t], PURE
        if t == 'bool':
            return Make('True' if e.value else 'False', (), ()), BOOL, PURE
        if t in ('var', 'con'):
            return self.name(e, scope)
        if t == 'app':
            if e.head.ref == ('print',):
                return self.prim('print', e.args, scope)
            head, ht, uses = self.term(e.head, scope)
            return self.args(head, ht, uses, e.args, scope)
        if t == 'lam':
            shape = want is not None and parts(want)
            v = Local(e.name, shape[0] if shape else self.type(e.param_ty))
            body, bt, uses = self.term(e.body, {**scope, e.name: v}, shape[1] if shape else None)
            return Lam(v, uses, body), fun(v.type, bt, uses), PURE
        if t in ('let', 'seq'):
            value, vt, before = self.term(e.value if t == 'let' else e.first, scope)
            v = Local(e.name if t == 'let' else '_', vt)
            body, bt, after = self.term(e.body if t == 'let' else e.then, {**scope, e.name: v} if t == 'let' else scope, want)
            return Let(v, value, body), bt, before | after
        if t == 'if':
            c, _, uses = self.term(e.cond, scope)
            return self.arms(c, [('True', (), e.yes, scope), ('False', (), e.no, scope)], None, uses, want)
        if t == 'op':
            if e.op == '==':
                return self.prim('eq', [e.left, e.right], scope)
            return self.prim(OPS[e.op], [e.left, e.right], scope)
        if t == 'match':
            value, vt, uses = self.term(e.scrut, scope)
            arms, default = [], None
            for pat, body in e.arms:
                if pat[0] == 'var':
                    v = Local(pat[1], vt)
                    default = v, body, {**scope, pat[1]: v}
                    continue
                name, d = self.m.owner(pat[1])
                env = dict(zip(d.params, spine(vt)[1]))
                vs = tuple(Local(b, put(f, env)) for (b, _), f in zip(pat[2], d.ctors[pat[1]]))
                arms.append((pat[1], vs, body, {**scope, **{v.name: v for v in vs if v.name != '_'}}))
            return self.arms(value, arms, default, uses, want)
        raise Refused(e.where, f'the core has no form for {t}')

    def arms(self, value, arms, default, uses, want):
        done = []
        for body, scope in [a[2:] for a in arms] + ([default[1:]] if default else []):
            x, t, u = self.term(body, scope, want)
            want = t if want is None else want
            done.append(self.fit(x, t, want, body.where))
            uses |= u
        return Case(value, tuple((c, vs, b) for (c, vs, _, _), b in zip(arms, done)),
                    (default[0], done[-1]) if default else None), want, uses

    def prim(self, name, args, scope):
        done = [self.term(a, scope) for a in args]
        if name in ('print', 'eq'):
            name += done[0][1].name
        from .ir import PRIMS
        uses = PRIMS[name][2].union(*(u for _, _, u in done))
        return Prim(name, tuple(x for x, _, _ in done)), PRIMS[name][1], uses

    def name(self, e, scope):
        ref = e.ref
        if ref[0] == 'local':
            return scope[e.name], scope[e.name].type, PURE
        inferred = self.type(e.ty)
        if ref[0] == 'builtin':
            v = Local('n', NAT)
            return Lam(v, PURE, Prim(ref[1], (v,))), fun(NAT, TEXT), PURE
        if ref[0] == 'fun':
            s, t = self.sigs[e.name]
            return self.use(Global(e.name), t, s.rigids, s.given, inferred, e.where)
        if ref[0] == 'method':
            cls = self.p.methods[e.name]
            s, params = self.p.classes[cls]['methods'][e.name], self.m.classes[cls].params
            args, record = self.instance(cls, self.type(ref[2][0]), e.where)
            env = dict(zip(params, args))
            return self.use(Select(record, e.name), put(self.type(s.ty), env), s.rigids, s.given[1:], inferred, e.where, env)
        name, d = self.m.owner(e.name)
        fields = d.ctors[e.name]
        result = inferred
        for _ in fields:
            result = parts(result)[1]
        types = spine(result)[1]
        vs = tuple(Local('x', put(f, dict(zip(d.params, types)))) for f in fields)
        x, t = Make(e.name, types, vs), result
        for v in reversed(vs):
            x, t = Lam(v, PURE, x), fun(v.type, t)
        return x, t, PURE
