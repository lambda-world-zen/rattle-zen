"""Specialised core to Rattle source, for the back end that already has the ARM64 and library-cache work.

A definition with n leading parameters is a function of n parameters, called directly when it gets them all. Any
other function value is a shared closure. A definition whose last act is to call itself is a loop. A field through which a data type could contain itself is boxed.
"""
from compiler.hkt.rzc import rust_string
from compiler.inference import Con
from .ir import (BOOL, NAT, TEXT, UNIT, Call, Case, Global, Lam, Let, Lit, Local, Make, Prim, applied, fun, parts, put,
                 show, spine)
from .passes import rebuild

SCALARS = {NAT: 'usize', TEXT: 'String', BOOL: 'bool', UNIT: '()'}
PRIMS = {'addNat': '({} + {})', 'subNat': '({}).saturating_sub({})', 'mulNat': '({} * {})', 'ltNat': '({} < {})',
         'joinText': 'format!("{{}}{{}}", {}, {})', 'showNat': 'format!("{{}}", {})',
         **{'eq' + t: '({} == {})' for t in ('Nat', 'Text', 'Bool', 'Unit')},
         **{'print' + t: 'println!("{{}}", {})' for t in ('Nat', 'Text', 'Bool')}}


class Lower:
    def __init__(self, module):
        self.m, self.enums, self.order, self.n = module, {}, [], 0
        self.names = {name: f'f{i}_' + ''.join(c if c.isalnum() and c.isascii() else '_' for c in name)
                      for i, name in enumerate(module.globals)}

    def fresh(self):
        self.n += 1
        return f'v{self.n}'

    def type(self, t):
        if t in SCALARS:
            return SCALARS[t]
        f = parts(t)
        if f:
            return f'Rc<dyn Fn({self.type(f[0])}) -> {self.type(f[1])}>'
        if t not in self.enums:
            self.enums[t] = f'D{len(self.enums)}_{spine(t)[0].name}'
            self.order.append(t)
        return self.enums[t]

    def fields(self, t, ctor):
        """The field types of a constructor of t, each with whether it is boxed."""
        head, args = spine(t)
        d = self.m.datas[head.name]
        fields = [put(f, dict(zip(d.params, args))) for f in d.ctors[ctor]]
        return [(f, self.reaches(f, t)) for f in fields]

    def reaches(self, t, goal):
        seen, todo = set(), [t]
        while todo:
            t = todo.pop()
            if t == goal:
                return True
            if t in seen or t in SCALARS or parts(t):
                continue
            if len(seen) > 1000:
                raise SystemExit(f'refused: {show(goal)[:60]} contains itself at ever larger types')
            seen.add(t)
            head, args = spine(t)
            d = self.m.datas[head.name]
            todo += [put(f, dict(zip(d.params, args))) for fs in d.ctors.values() for f in fs]
        return False

    def run(self, warmups=None):
        """Rattle source. With warmups, main runs once, then that often, then five times with its nanoseconds on stderr."""
        out = []
        for name, (t, e) in self.m.globals.items():
            params, types, scope = [], [], {}
            while isinstance(e, Lam):
                scope[e.var] = self.fresh()
                params.append(scope[e.var])
                types.append(self.type(e.var.type))
                t, e = parts(t)[1], e.body
            head = lambda names: f'fn {self.names[name]}({", ".join(f"{p}: {x}" for p, x in zip(names, types))}) -> {self.type(t)}'
            self.at = name, len(params)
            if params and self.again(e):
                self.held = [f'p{i}' for i in range(len(params))]
                start = ''.join(f'let {v} = {p}; ' for v, p in zip(params, self.held))
                out.append(f'{head([f"mut {p}" for p in self.held])} {{\n    loop {{ {start}{self.last(e, scope)} }}\n}}')
            else:
                out.append(f'{head(params)} {{\n    {self.term(e, scope)}\n}}')
        enums = []
        for t in self.order:        # grows while it is read: fields bring in more types
            ctors = []
            for c in self.m.datas[spine(t)[0].name].ctors:
                fs = [f'Rc<{self.type(f)}>' if boxed else self.type(f) for f, boxed in self.fields(t, c)]
                ctors.append(f'{c}({", ".join(fs)})' if fs else c)
            enums.append(f'#[derive(Clone)]\nenum {self.enums[t]} {{ {", ".join(ctors)} }}')
        return '\n'.join(['#![dialect(Rust)]', '#![targets("x86_64-linux")]',
                          '#![allow(non_camel_case_types, non_snake_case, unused_variables, dead_code)]', 'use std::rc::Rc;', '']
                         + enums + out + [self.entry(warmups), ''])

    def entry(self, warmups):
        main = f'{self.names["main"]}(());'
        if warmups is None:
            return f'fn main() {{ {main} }}'
        return (f'fn main() {{\n    for _ in 0..{warmups + 1} {{ {main} }}\n    for _ in 0..5 {{ let start = std::time::Instant::now(); '
                f'{main} eprintln!("{{}}", start.elapsed().as_nanos()); }}\n}}')

    def itself(self, e):
        """The arguments when e calls the definition it is in with all of them."""
        args = []
        while isinstance(e, Call):
            args.insert(0, e.argument)
            e = e.head
        return args if isinstance(e, Global) and (e.name, len(args)) == self.at else None

    def again(self, e):
        """Whether the last act of e can be to call its own definition."""
        if isinstance(e, Let):
            return self.again(e.body)
        if isinstance(e, Case):
            return any(self.again(b) for b in [a[2] for a in e.arms] + ([e.default[1]] if e.default else []))
        return self.itself(e) is not None

    def last(self, e, scope):
        """Statements that return e, or go round the loop with new parameters."""
        if isinstance(e, Let):
            v = self.fresh()
            return f'let {v}: {self.type(e.var.type)} = {self.term(e.value, scope)}; {self.last(e.body, {**scope, e.var: v})}'
        if isinstance(e, Case):
            return self.case(e, scope, self.last)
        args = self.itself(e)
        if args is None:
            return f'return {self.term(e, scope)};'
        new = [self.fresh() for _ in args]
        return ''.join(f'let {v} = {self.term(a, scope)}; ' for v, a in zip(new, args)) + \
            ''.join(f'{p} = {v}; ' for p, v in zip(self.held, new)) + 'continue;'

    def term(self, e, scope):
        if isinstance(e, Local):
            return scope[e] if e.type in (NAT, BOOL, UNIT) else f'{scope[e]}.clone()'
        if isinstance(e, Lit):
            return '()' if e.value == () else f'String::from({rust_string(e.value)})' if isinstance(e.value, str) else f'{e.value}usize'
        if isinstance(e, Prim):
            return PRIMS[e.name].format(*(self.term(a, scope) for a in e.args))
        if isinstance(e, Let):
            v = self.fresh()
            return f'{{ let {v}: {self.type(e.var.type)} = {self.term(e.value, scope)}; {self.term(e.body, {**scope, e.var: v})} }}'
        if isinstance(e, Lam):
            return self.closure(e, scope)
        if isinstance(e, Make):
            if e.ctor in ('True', 'False'):
                return e.ctor.lower()
            t = applied(self.m.con(self.m.owner(e.ctor)[0]), e.types)
            fs = [f'Rc::new({self.term(x, scope)})' if boxed else self.term(x, scope)
                  for x, (_, boxed) in zip(e.fields, self.fields(t, e.ctor))]
            return f'{self.type(t)}::{e.ctor}' + (f'({", ".join(fs)})' if fs else '')
        if isinstance(e, (Global, Call)):
            return self.call(e, scope)
        return self.case(e, scope)

    def call(self, e, scope):
        args, h = [], e
        while isinstance(h, Call):
            args.insert(0, h.argument)
            h = h.head
        if isinstance(h, Global):
            t, body = self.m.globals[h.name]
            arity = 0
            while isinstance(body, Lam):
                arity, body = arity + 1, body.body
            if len(args) < arity:       # not all arguments yet: evaluate those given, then a closure over the rest
                vs = [Local('x', None) for _ in args]
                lets = ''
                for i, a in enumerate(args):
                    v, vs[i] = self.fresh(), Local('x', parts(t)[0])
                    lets += f'let {v}: {self.type(vs[i].type)} = {self.term(a, scope)}; '
                    scope, t = {**scope, vs[i]: v}, parts(t)[1]
                rest = []
                for _ in range(arity - len(args)):
                    a, t, uses = parts(t)
                    rest.append((Local('x', a), uses))
                x = h
                for v in vs + [v for v, _ in rest]:
                    x = Call(x, v)
                for v, uses in reversed(rest):
                    x = Lam(v, uses, x)
                return f'{{ {lets}{self.closure(x, scope)} }}'
            out = f'{self.names[h.name]}({", ".join(self.term(a, scope) for a in args[:arity])})'
            args = args[arity:]
        else:
            out = self.term(h, scope)
        for a in args:
            out = f'({out})({self.term(a, scope)})'
        return out

    def closure(self, e, scope):
        v = self.fresh()
        held = {}

        def go(x):
            if isinstance(x, Local) and x in scope:
                held[scope[x]] = x
            return rebuild(x, go, lambda w: w)
        go(e.body)
        grab = ''.join(f'let {c} = {c}.clone(); ' for c in held)
        return (f'{{ {grab}let r: Rc<dyn Fn({self.type(e.var.type)}) -> {self.type(self.of(e.body))}> = '
                f'Rc::new(move |{v}: {self.type(e.var.type)}| -> {self.type(self.of(e.body))} '
                f'{{ {self.term(e.body, {**scope, e.var: v})} }}); r }}')

    def case(self, e, scope, then=None):
        then = then or self.term
        t = self.of(e.value)
        arms = []
        for c, vs, body in e.arms:
            inner, names, open_ = dict(scope), [], ''
            for v, (f, boxed) in zip(vs, () if t == BOOL else self.fields(t, c)):
                inner[v] = self.fresh()
                names.append(inner[v])
                if boxed:
                    open_ += f'let {inner[v]}: {self.type(f)} = (*{inner[v]}).clone(); '
            pattern = c.lower() if t == BOOL else f'{self.type(t)}::{c}' + (f'({", ".join(names)})' if names else '')
            arms.append(f'{pattern} => {{ {open_}{then(body, inner)} }}')
        if e.default:
            v = self.fresh()
            arms.append(f'{v} => {{ {then(e.default[1], {**scope, e.default[0]: v})} }}')
        return f'(match {self.term(e.value, scope)} {{ {", ".join(arms)} }})'

    def of(self, e):
        """The type of a checked term. Every binder carries its type, so nothing is inferred."""
        if isinstance(e, Local):
            return e.type
        if isinstance(e, Global):
            return self.m.globals[e.name][0]
        if isinstance(e, Lit):
            return {int: NAT, str: TEXT, tuple: UNIT}[type(e.value)]
        if isinstance(e, Lam):
            return fun(e.var.type, self.of(e.body), e.uses)
        if isinstance(e, Call):
            return parts(self.of(e.head))[1]
        if isinstance(e, Let):
            return self.of(e.body)
        if isinstance(e, Make):
            return applied(self.m.con(self.m.owner(e.ctor)[0]), e.types)
        if isinstance(e, Case):
            return self.of(e.arms[0][2] if e.arms else e.default[1])
        from .ir import PRIMS as TYPES
        return TYPES[e.name][1]
