#!/usr/bin/env python3
"""Rattle Zen compiler with higher-kinded types and type classes.

    python3 lang/compiler/hkt/rzc.py check|emit|build|run FILE.rz [-o OUT]

The standard library lang/std/typeclass/prelude.rz is read first. Kinds are checked before any type: a type
constructor such as Option has kind Type -> Type, and `f a` needs f : k1 -> k2 and a : k1. Classes range over
constructors of any kind, so Functor, Applicative, Monad and MonadError are written once. Instances are coherent:
one per class and head constructor, each with its superclass instances. A missing or ambiguous instance is refused
at the call, with its line and column. The checked program is specialised for every type it is used at and lowered
to plain Rattle, so no dictionary or dynamic dispatch remains in the output. Absence is Option or Result: there is
no null, no default value and no unsafe in the surface language.
"""
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1]))
from compiler import noenv
PRELUDE = HERE.parent.parent / 'std' / 'typeclass' / 'prelude.rz'
CONCURRENT = HERE.parent.parent / 'std' / 'typeclass' / 'concurrent.rz'
FIBER_RUNTIME = HERE.parent.parent / 'runtime' / 'fiber' / 'fiber.rt'
# The fiber runtime's primitives: signatures in concurrent.rz, bodies in IO_GLUE, arity as written there.
PRIMS = {'ioPure': 1, 'ioBind': 2, 'ioBoth': 3, 'ioRace': 2, 'ioTimeout': 2, 'ioSleep': 1, 'ioGuarantee': 2,
         'ioPrint': 1, 'ioNever': 0, 'ioStart': 1, 'ioJoin': 1, 'ioCancel': 1, 'ioRun': 1}
PRIM_TYPES = ('Io', 'Fiber')


class Refused(Exception):
    def __init__(self, where, message):
        super().__init__(f'{where}: {message}')


# ---------------------------------------------------------------- lexing and layout

KEYWORDS = {'data', 'class', 'instance', 'extends', 'match', 'with', 'if', 'then', 'else', 'let', 'in'}
TOKEN = re.compile(r'''(?P<space>[ \t]+)|(?P<comment>--(?!>)[^\n]*)|(?P<num>\d+)|(?P<str>"(?:[^"\\\n]|\\.)*")
    |(?P<name>[A-Za-z_][A-Za-z0-9_']*)|(?P<sym>->|=>|\+\+|==|[-+*<:=|\\(),{}])''', re.X)


class Tok:
    def __init__(self, kind, text, where):
        self.kind, self.text, self.where = kind, text, where

    def __repr__(self):
        return f'{self.kind}:{self.text}'


def lex(path, text):
    noenv.check(path, text)
    """Tokens with Python-style layout: NEWLINE, INDENT and DEDENT outside brackets."""
    out, stack, depth = [], [0], 0
    for number, line in enumerate(text.splitlines(), 1):
        body = line.split('--', 1)[0] if re.match(r'^\s*--(?!>)', line) else line
        if not body.strip():
            continue
        col = len(body) - len(body.lstrip(' '))
        if '\t' in body[:col]:
            raise Refused(f'{path}:{number}:1', 'indent with spaces, not tabs')
        if depth == 0:
            if col > stack[-1]:
                stack.append(col)
                out.append(Tok('INDENT', '', f'{path}:{number}:{col + 1}'))
            while col < stack[-1]:
                stack.pop()
                out.append(Tok('DEDENT', '', f'{path}:{number}:{col + 1}'))
            if col != stack[-1]:
                raise Refused(f'{path}:{number}:{col + 1}', 'indentation does not match any outer line')
        pos = 0
        while pos < len(body):
            m = TOKEN.match(body, pos)
            if not m:
                raise Refused(f'{path}:{number}:{pos + 1}', f'unexpected character {body[pos]!r}')
            kind, value = m.lastgroup, m.group()
            where = f'{path}:{number}:{pos + 1}'
            pos = m.end()
            if kind in ('space', 'comment'):
                continue
            if kind == 'name' and value in KEYWORDS:
                kind = 'kw'
            if value in '({':
                depth += 1
            elif value in ')}':
                depth = max(0, depth - 1)
            out.append(Tok(kind, value, where))
        if depth == 0:
            out.append(Tok('NEWLINE', '', f'{path}:{number}:{len(body) + 1}'))
    while len(stack) > 1:
        stack.pop()
        out.append(Tok('DEDENT', '', f'{path}:end'))
    out.append(Tok('EOF', '', f'{path}:end'))
    return out


# ---------------------------------------------------------------- syntax

class Node:
    def __init__(self, tag, where, **fields):
        self.tag, self.where, self.ty = tag, where, None
        self.__dict__.update(fields)


class Parser:
    def __init__(self, tokens):
        self.t, self.i = tokens, 0

    def peek(self, k=0):
        return self.t[self.i + k]

    def at(self, text, kind=None):
        tok = self.peek()
        return tok.text == text and (kind is None or tok.kind == kind) and tok.kind not in ('str',)

    def take(self, text=None, kind=None):
        tok = self.peek()
        if (text is not None and (tok.text != text or tok.kind == 'str')) or (kind is not None and tok.kind != kind):
            want = text or kind
            raise Refused(tok.where, f'expected {want}, found {tok.text or tok.kind}')
        self.i += 1
        return tok

    def skip_newlines(self):
        while self.peek().kind == 'NEWLINE':
            self.i += 1

    def lower(self):
        tok = self.take(kind='name')
        if not tok.text[0].islower() and tok.text[0] != '_':
            raise Refused(tok.where, f'expected a lower-case name, found {tok.text}')
        return tok

    def upper(self):
        tok = self.take(kind='name')
        if not tok.text[0].isupper():
            raise Refused(tok.where, f'expected a capitalised name, found {tok.text}')
        return tok

    # programs
    def program(self):
        decls = []
        self.skip_newlines()
        while self.peek().kind != 'EOF':
            decls.append(self.decl())
            self.skip_newlines()
        return decls

    def decl(self):
        tok = self.peek()
        if tok.text == 'data' and tok.kind == 'kw':
            return self.data()
        if tok.text == 'class' and tok.kind == 'kw':
            return self.klass()
        if tok.text == 'instance' and tok.kind == 'kw':
            return self.instance()
        if tok.kind == 'name' and self.peek(1).text == ':':
            name = self.lower()
            self.take(':')
            scheme = self.scheme()
            self.take(kind='NEWLINE')
            return Node('sig', tok.where, name=name.text, scheme=scheme)
        return self.define()

    def data(self):
        where = self.take('data').where
        name = self.upper().text
        params = []
        while self.peek().kind == 'name':
            params.append(self.lower().text)
        self.take('=')
        ctors = [self.ctor()]
        while self.at('|'):
            self.take('|')
            ctors.append(self.ctor())
        self.take(kind='NEWLINE')
        return Node('data', where, name=name, params=params, ctors=ctors)

    def ctor(self):
        tok = self.upper()
        fields = []
        while self.peek().kind == 'name' or self.at('('):
            fields.append(self.atype())
        return (tok.text, fields, tok.where)

    def kind(self):
        if self.at('('):
            self.take('(')
            k = self.kind()
            self.take(')')
        else:
            tok = self.take(kind='name')
            if tok.text != 'Type':
                raise Refused(tok.where, f'a kind is Type or k -> k, not {tok.text}')
            k = KType
        if self.at('->'):
            self.take('->')
            return KArr(k, self.kind())
        return k

    def klass(self):
        where = self.take('class').where
        name = self.upper().text
        params = []
        while self.at('('):
            self.take('(')
            var = self.lower().text
            self.take(':')
            params.append((var, self.kind()))
            self.take(')')
        if not params:
            raise Refused(where, f'class {name} needs a parameter such as (f : Type -> Type)')
        supers = []
        if self.at('extends'):
            self.take('extends')
            supers.append(self.upper().text)
            while self.at(','):
                self.take(',')
                supers.append(self.upper().text)
        self.take(kind='NEWLINE')
        self.take(kind='INDENT')
        methods = []
        while self.peek().kind != 'DEDENT':
            tok = self.lower()
            self.take(':')
            methods.append((tok.text, self.scheme(), tok.where))
            self.take(kind='NEWLINE')
        self.take(kind='DEDENT')
        return Node('class', where, name=name, params=params, supers=supers, methods=methods)

    def instance(self):
        where = self.take('instance').where
        name = self.upper().text
        args = [self.atype()]
        while self.peek().kind == 'name' or self.at('('):
            args.append(self.atype())
        self.take(kind='NEWLINE')
        members = []
        if self.peek().kind == 'INDENT':
            self.take(kind='INDENT')
            while self.peek().kind != 'DEDENT':
                members.append(self.define())
            self.take(kind='DEDENT')
        return Node('instance', where, name=name, args=args, members=members)

    def define(self):
        tok = self.lower()
        params = []
        while self.peek().kind == 'name':
            params.append(self.lower())
        self.take('=')
        if self.peek().kind == 'NEWLINE':
            self.take(kind='NEWLINE')
            body = self.block()
        else:
            body = self.expr()
            self.take(kind='NEWLINE')
        return Node('def', tok.where, name=tok.text, params=[(p.text, p.where) for p in params], body=body)

    def block(self):
        where = self.take(kind='INDENT').where
        steps = []
        while self.peek().kind != 'DEDENT':
            if self.at('let', 'kw') and not self._let_in():
                tok = self.take('let')
                name = self.lower()
                self.take('=')
                steps.append(('let', name.text, name.where, self.expr()))
            else:
                steps.append(('do', None, self.peek().where, self.expr()))
            self.take(kind='NEWLINE')
        self.take(kind='DEDENT')
        if steps[-1][0] != 'do':
            raise Refused(steps[-1][2], 'a block ends with an expression, not a let')
        body = steps[-1][3]
        for kind, name, w, e in reversed(steps[:-1]):
            body = Node('let', w, name=name, value=e, body=body) if kind == 'let' else Node('seq', w, first=e, then=body)
        return body

    def _let_in(self):
        depth, j = 0, self.i
        while self.t[j].kind not in ('NEWLINE', 'EOF'):
            if self.t[j].text in ('(', '{'):
                depth += 1
            elif self.t[j].text in (')', '}'):
                depth -= 1
            elif self.t[j].text == 'in' and self.t[j].kind == 'kw' and depth == 0:
                return True
            j += 1
        return False

    # types
    def scheme(self):
        start = self.i
        cons = []
        try:
            cons = self.constraints()
            self.take('=>')
        except Refused:
            self.i, cons = start, []
        return (cons, self.type())

    def constraints(self):
        if self.at('('):
            self.take('(')
            cons = [self.constraint()]
            while self.at(','):
                self.take(',')
                cons.append(self.constraint())
            self.take(')')
            return cons
        return [self.constraint()]

    def constraint(self):
        tok = self.upper()
        args = [self.atype()]
        while self.peek().kind == 'name' or self.at('('):
            args.append(self.atype())
        return (tok.text, args, tok.where)

    def type(self):
        left = self.btype()
        if self.at('->'):
            where = self.take('->').where
            ability = None
            if self.at('{'):
                self.take('{')
                ability = self.upper().text
                self.take('}')
            return ('fun', left, self.type(), ability, where)
        return left

    def btype(self):
        head = self.atype()
        while self.peek().kind == 'name' or self.at('('):
            arg = self.atype()
            head = ('app', head, arg, arg[-1])
        return head

    def atype(self):
        tok = self.peek()
        if self.at('('):
            self.take('(')
            if self.at(')'):
                self.take(')')
                return ('con', 'Unit', tok.where)
            t = self.type()
            self.take(')')
            return t
        tok = self.take(kind='name')
        return ('con' if tok.text[0].isupper() else 'var', tok.text, tok.where)

    # expressions
    def expr(self):
        tok = self.peek()
        if self.at('\\'):
            self.take('\\')
            params = [self.lower()]
            while self.peek().kind == 'name':
                params.append(self.lower())
            self.take('->')
            body = self.expr()
            for p in reversed(params):
                body = Node('lam', p.where, name=p.text, body=body)
            return body
        if self.at('let', 'kw'):
            self.take('let')
            name = self.lower()
            self.take('=')
            value = self.expr()
            self.take('in')
            return Node('let', name.where, name=name.text, value=value, body=self.expr())
        if self.at('if', 'kw'):
            self.take('if')
            c = self.expr()
            self.take('then')
            a = self.expr()
            self.take('else')
            return Node('if', tok.where, cond=c, yes=a, no=self.expr())
        if self.at('match', 'kw'):
            self.take('match')
            scrut = self.expr()
            self.take('with')
            arms = []
            layout = self.peek().kind == 'NEWLINE'
            if layout:
                self.take(kind='NEWLINE')
                self.take(kind='INDENT')
            while self.at('|'):
                self.take('|')
                pat = self.pattern()
                self.take('->')
                arms.append((pat, self.expr()))
                if layout:
                    self.take(kind='NEWLINE')
            if layout:
                self.take(kind='DEDENT')
                self.i -= 1
                self.t[self.i] = Tok('NEWLINE', '', self.t[self.i].where)
            if not arms:
                raise Refused(tok.where, 'a match needs at least one arm')
            return Node('match', tok.where, scrut=scrut, arms=arms)
        return self.compare()

    def compare(self):
        left = self.additive()
        if self.at('==') or self.at('<'):
            op = self.take()
            return Node('op', op.where, op=op.text, left=left, right=self.additive())
        return left

    def additive(self):
        left = self.multiplicative()
        while self.at('+') or self.at('-') or self.at('++'):
            op = self.take()
            left = Node('op', op.where, op=op.text, left=left, right=self.multiplicative())
        return left

    def multiplicative(self):
        left = self.application()
        while self.at('*'):
            op = self.take()
            left = Node('op', op.where, op=op.text, left=left, right=self.application())
        return left

    def application(self):
        head = self.aexpr()
        args = []
        while self.peek().kind in ('name', 'num', 'str') or self.at('('):
            args.append(self.aexpr())
        return Node('app', head.where, head=head, args=args) if args else head

    def aexpr(self):
        tok = self.peek()
        if tok.kind == 'num':
            self.i += 1
            if int(tok.text) >= 2 ** 64:
                raise Refused(tok.where, 'a Nat is below 2^64')
            return Node('nat', tok.where, value=int(tok.text))
        if tok.kind == 'str':
            self.i += 1
            return Node('text', tok.where, value=re.sub(r'\\(.)', lambda m: {'n': '\n', 't': '\t'}.get(m.group(1), m.group(1)),
                                                    tok.text[1:-1]))
        if self.at('('):
            self.take('(')
            if self.at(')'):
                self.take(')')
                return Node('unit', tok.where)
            e = self.expr()
            self.take(')')
            return e
        tok = self.take(kind='name')
        if tok.text in ('True', 'False'):
            return Node('bool', tok.where, value=tok.text == 'True')
        return Node('con' if tok.text[0].isupper() else 'var', tok.where, name=tok.text)

    def pattern(self):
        tok = self.peek()
        if tok.kind == 'name' and tok.text[0].isupper():
            self.i += 1
            binds = []
            while self.peek().kind == 'name':
                binds.append(self.lower())
            return ('con', tok.text, [(b.text, b.where) for b in binds], tok.where)
        name = self.lower()
        return ('var', name.text, [], name.where)


# ---------------------------------------------------------------- kinds

class KindT:
    pass


class _KType(KindT):
    def __repr__(self):
        return 'Type'


KType = _KType()


class KArr(KindT):
    def __init__(self, a, b):
        self.a, self.b = a, b

    def __repr__(self):
        a = f'({self.a})' if isinstance(self.a, KArr) else str(self.a)
        return f'{a} -> {self.b}'


class KVar(KindT):
    def __init__(self):
        self.ref = None

    def __repr__(self):
        return str(kprune(self)) if self.ref else 'Type'


def kprune(k):
    while isinstance(k, KVar) and k.ref is not None:
        k = k.ref
    return k


def kunify(a, b, where, what):
    whole = kshow(a), kshow(b)
    try:
        _kunify(a, b, where, what)
    except Refused:
        raise Refused(where, f'{what} has kind {whole[1]} but is used as kind {whole[0]}') from None


def _kunify(a, b, where, what):
    a, b = kprune(a), kprune(b)
    if a is b:
        return
    if isinstance(a, KVar):
        if koccurs(a, b):
            raise Refused(where, f'{what} would need an infinite kind')
        a.ref = b
        return
    if isinstance(b, KVar):
        return _kunify(b, a, where, what)
    if isinstance(a, KArr) and isinstance(b, KArr):
        _kunify(a.a, b.a, where, what)
        _kunify(a.b, b.b, where, what)
        return
    if a is KType and b is KType:
        return
    raise Refused(where, f'{what} has kind {kshow(b)} but is used as kind {kshow(a)}')


def koccurs(v, k):
    k = kprune(k)
    return k is v or (isinstance(k, KArr) and (koccurs(v, k.a) or koccurs(v, k.b)))


def kshow(k):
    k = kprune(k)
    if isinstance(k, KArr):
        a = kshow(k.a)
        return f'({a}) -> {kshow(k.b)}' if isinstance(kprune(k.a), KArr) else f'{a} -> {kshow(k.b)}'
    return 'Type'


def kdefault(k):
    k = kprune(k)
    if isinstance(k, KVar):
        k.ref = KType
        return KType
    if isinstance(k, KArr):
        return KArr(kdefault(k.a), kdefault(k.b))
    return k


# ---------------------------------------------------------------- types

class Ty:
    pass


class TCon(Ty):
    def __init__(self, name):
        self.name = name


class TApp(Ty):
    def __init__(self, f, a):
        self.f, self.a = f, a


class TFun(Ty):
    def __init__(self, a, b):
        self.a, self.b = a, b


class TRigid(Ty):
    """A type variable named in a signature: fixed while its definition is checked."""

    def __init__(self, name, kind):
        self.name, self.kind = name, kind


class TMeta(Ty):
    count = 0

    def __init__(self):
        TMeta.count += 1
        self.id, self.ref = TMeta.count, None


def prune(t):
    while isinstance(t, TMeta) and t.ref is not None:
        t = t.ref
    return t


def show(t, top=True):
    t = prune(t)
    if isinstance(t, TCon):
        return t.name
    if isinstance(t, (TRigid,)):
        return t.name
    if isinstance(t, TMeta):
        return f'?{t.id}'
    if isinstance(t, TApp):
        s = f'{show(t.f, True)} {show(t.a, False)}'
        return s if top else f'({s})'
    if isinstance(t, TFun):
        a = prune(t.a)
        s = f'{show(a, False) if isinstance(a, TFun) else show(a)} -> {show(t.b)}'
        return s if top else f'({s})'


def occurs(m, t):
    t = prune(t)
    if t is m:
        return True
    if isinstance(t, TApp):
        return occurs(m, t.f) or occurs(m, t.a)
    if isinstance(t, TFun):
        return occurs(m, t.a) or occurs(m, t.b)
    return False


def unify(a, b, where, context=''):
    a, b = prune(a), prune(b)
    if a is b:
        return
    if isinstance(a, TMeta):
        if occurs(a, b):
            raise Refused(where, f'{context}a type would contain itself: {show(a)} and {show(b)}')
        a.ref = b
        return
    if isinstance(b, TMeta):
        return unify(b, a, where, context)
    if isinstance(a, TCon) and isinstance(b, TCon) and a.name == b.name:
        return
    if isinstance(a, TRigid) and isinstance(b, TRigid) and a is b:
        return
    if isinstance(a, TApp) and isinstance(b, TApp):
        unify(a.f, b.f, where, context)
        unify(a.a, b.a, where, context)
        return
    if isinstance(a, TFun) and isinstance(b, TFun):
        unify(a.a, b.a, where, context)
        unify(a.b, b.b, where, context)
        return
    if isinstance(a, TApp) and isinstance(head(a), TMeta) or isinstance(b, TApp) and isinstance(head(b), TMeta):
        raise Refused(where, f'{context}expected a value inside a type constructor (such as Option Nat), found '
                             f'{show(b if isinstance(a, TApp) else a)}')
    raise Refused(where, f'{context}expected {show(a)}, found {show(b)}')


def subst(t, env):
    t = prune(t)
    if isinstance(t, TRigid):
        return env.get(t, t)
    if isinstance(t, TApp):
        return TApp(subst(t.f, env), subst(t.a, env))
    if isinstance(t, TFun):
        return TFun(subst(t.a, env), subst(t.b, env))
    return t


def head(t):
    t = prune(t)
    while isinstance(t, TApp):
        t = prune(t.f)
    return t


def match_type(pattern, t, env):
    """Bind the rigid variables of pattern so that it equals the concrete type t."""
    pattern, t = prune(pattern), prune(t)
    if isinstance(pattern, TRigid):
        if pattern in env:
            return same(env[pattern], t)
        env[pattern] = t
        return True
    if isinstance(pattern, TCon):
        return isinstance(t, TCon) and t.name == pattern.name
    if isinstance(pattern, TApp):
        return isinstance(t, TApp) and match_type(pattern.f, t.f, env) and match_type(pattern.a, t.a, env)
    if isinstance(pattern, TFun):
        return isinstance(t, TFun) and match_type(pattern.a, t.a, env) and match_type(pattern.b, t.b, env)
    return False


def same(a, b):
    a, b = prune(a), prune(b)
    if isinstance(a, TCon) and isinstance(b, TCon):
        return a.name == b.name
    if isinstance(a, TApp) and isinstance(b, TApp):
        return same(a.f, b.f) and same(a.a, b.a)
    if isinstance(a, TFun) and isinstance(b, TFun):
        return same(a.a, b.a) and same(a.b, b.b)
    return a is b


def ground(t):
    t = prune(t)
    if isinstance(t, (TMeta, TRigid)):
        return False
    if isinstance(t, TApp):
        return ground(t.f) and ground(t.a)
    if isinstance(t, TFun):
        return ground(t.a) and ground(t.b)
    return True


# ---------------------------------------------------------------- the checker

BUILTIN = {'Nat': KType, 'Text': KType, 'Bool': KType, 'Unit': KType}


class Scheme:
    """A checked signature: rigid variables, given constraints and a type."""

    def __init__(self, rigids, given, ty, ability):
        self.rigids, self.given, self.ty, self.ability = rigids, given, ty, ability


class Program:
    def __init__(self):
        self.kinds = dict(BUILTIN)
        self.datas = {}         # name -> (params as rigids, ctors {name: [field types]}, recursive field flags)
        self.ctors = {}         # ctor -> data name
        self.classes = {}       # name -> class info
        self.methods = {}       # method -> class name
        self.instances = {}     # (class, head name) -> instance info
        self.sigs = {}          # function -> Scheme
        self.prims = {}         # runtime primitives declared in lang/std, lowered by IO_GLUE
        self.defs = {}          # function -> def node
        self.order = []

    # kinds of written types
    def kind_of(self, syn, scope, what):
        tag = syn[0]
        if tag == 'con':
            if syn[1] not in self.kinds:
                raise Refused(syn[2], f'unknown type {syn[1]}')
            return self.kinds[syn[1]]
        if tag == 'var':
            if syn[1] not in scope:
                scope[syn[1]] = KVar()
            return scope[syn[1]]
        if tag == 'app':
            f = self.kind_of(syn[1], scope, what)
            a = self.kind_of(syn[2], scope, what)
            result = KVar()
            kunify(KArr(a, result), f, syn[3], f'{syn_show(syn[1])}')
            return result
        if tag == 'fun':
            kunify(KType, self.kind_of(syn[1], scope, what), syn[4], syn_show(syn[1]))
            kunify(KType, self.kind_of(syn[2], scope, what), syn[4], syn_show(syn[2]))
            return KType

    def to_type(self, syn, rigids):
        tag = syn[0]
        if tag == 'con':
            return TCon(syn[1])
        if tag == 'var':
            return rigids[syn[1]]
        if tag == 'app':
            return TApp(self.to_type(syn[1], rigids), self.to_type(syn[2], rigids))
        return TFun(self.to_type(syn[1], rigids), self.to_type(syn[2], rigids))

    def scheme(self, syn, where, fixed=None, fixed_kinds=None):
        """Check a written scheme: kinds first, then constraints. fixed binds class or instance variables."""
        cons, ty = syn
        scope = dict(fixed_kinds or {})
        for cname, args, w in cons:
            info = self.classes.get(cname)
            if not info:
                raise Refused(w, f'unknown class {cname}')
            if len(args) != len(info['params']):
                raise Refused(w, f'{cname} takes {len(info["params"])} type argument(s)')
            for (pname, pkind), arg in zip(info['params'], args):
                kunify(pkind, self.kind_of(arg, scope, syn_show(arg)), w, syn_show(arg))
        kunify(KType, self.kind_of(ty, scope, syn_show(ty)), where, syn_show(ty))
        rigids = dict(fixed or {})
        for name, k in scope.items():
            if name not in rigids:
                rigids[name] = TRigid(name, kdefault(k))
        given = [(c, [self.to_type(a, rigids) for a in args], w) for c, args, w in cons]
        return Scheme([r for n, r in rigids.items() if not fixed or n not in fixed], given, self.to_type(ty, rigids),
                      abilities(ty))

    def load(self, decls):
        sigs = {}
        for d in decls:
            if d.tag == 'data':
                if d.name in self.kinds:
                    raise Refused(d.where, f'type {d.name} is defined twice')
                self.kinds[d.name] = KVar()
        for name in PRIM_TYPES:
            self.kinds.setdefault(name, KArr(KType, KType))
        for d in decls:
            if d.tag == 'data':
                self.load_data(d)
        for d in decls:
            if d.tag == 'class':
                self.load_class(d)
        for d in decls:
            if d.tag == 'sig':
                if d.name in sigs or d.name in self.methods:
                    raise Refused(d.where, f'{d.name} already has a signature')
                sigs[d.name] = d
            elif d.tag == 'def':
                if d.name in self.defs:
                    raise Refused(d.where, f'{d.name} is defined twice')
                if d.name not in sigs:
                    raise Refused(d.where, f'{d.name} needs a signature, such as {d.name} : Nat -> Nat')
                self.defs[d.name] = d
                self.order.append(d.name)
        for name, d in sigs.items():
            if name not in self.defs and name in PRIMS and str(d.where).startswith('lang/std/'):
                self.prims[name] = True
                self.sigs[name] = self.scheme(d.scheme, d.where)
                continue
            if name not in self.defs:
                raise Refused(d.where, f'{name} has a signature but no definition')
            self.sigs[name] = self.scheme(d.scheme, d.where)
        for d in decls:
            if d.tag == 'instance':
                self.load_instance(d)
        for key, inst in self.instances.items():
            for sup in self.classes[key[0]]['supers']:
                if (sup, key[1]) not in self.instances:
                    raise Refused(inst['where'], f'instance {key[0]} {key[1]} needs an instance {sup} {key[1]} first')

    def load_data(self, d):
        scope = {p: KVar() for p in d.params}
        if len(scope) != len(d.params):
            raise Refused(d.where, f'{d.name} names a parameter twice')
        for cname, fields, w in d.ctors:
            if cname in self.ctors:
                raise Refused(w, f'constructor {cname} is defined twice')
            for f in fields:
                kunify(KType, self._field_kind(f, scope), w, syn_show(f))
        kind = KType
        for p in reversed(d.params):
            kind = KArr(kdefault(scope[p]), kind)
        kunify(self.kinds[d.name], kind, d.where, d.name)
        rigids = {p: TRigid(p, kprune(scope[p])) for p in d.params}
        used = set()
        ctors = {}
        for cname, fields, w in d.ctors:
            types = [self.to_type(f, rigids) for f in fields]
            ctors[cname] = (types, [mentions(f, d.name) for f in fields])
            used |= {n for f in fields for n in syn_vars(f)}
            self.ctors[cname] = d.name
        for p in d.params:
            if p not in used:
                raise Refused(d.where, f'parameter {p} of {d.name} is not used by any constructor')
        self.datas[d.name] = ([rigids[p] for p in d.params], ctors)

    def _field_kind(self, f, scope):
        for n in syn_vars(f):
            if n not in scope:
                raise Refused(syn_where(f), f'type variable {n} is not a parameter of this data type')
        return self.kind_of(f, scope, syn_show(f))

    def load_class(self, d):
        if d.name in self.classes:
            raise Refused(d.where, f'class {d.name} is defined twice')
        for s in d.supers:
            sup = self.classes.get(s)
            if not sup:
                raise Refused(d.where, f'unknown superclass {s}; define it before {d.name}')
            kunify(sup['params'][0][1], d.params[0][1], d.where, f'superclass {s} of {d.name}')
        info = {'name': d.name, 'params': d.params, 'supers': d.supers, 'methods': {}, 'where': d.where}
        self.classes[d.name] = info
        pk = {n: k for n, k in d.params}
        fixed = {n: TRigid(n, k) for n, k in d.params}
        info['rigids'] = [fixed[n] for n, _ in d.params]
        for mname, syn, w in d.methods:
            if mname in self.methods or mname in info['methods']:
                raise Refused(w, f'method {mname} is declared twice')
            s = self.scheme(syn, w, fixed, pk)
            used = set(syn_vars(syn[1]))
            if d.params[0][0] not in used:
                raise Refused(w, f'method {mname} must mention {d.params[0][0]}')
            s.given = [(d.name, info['rigids'], w)] + s.given
            info['methods'][mname] = s
            self.methods[mname] = d.name

    def load_instance(self, d):
        info = self.classes.get(d.name)
        if not info:
            raise Refused(d.where, f'unknown class {d.name}')
        if len(d.args) != len(info['params']):
            raise Refused(d.where, f'{d.name} takes {len(info["params"])} type argument(s)')
        scope = {}
        for (pname, pkind), arg in zip(info['params'], d.args):
            if arg[0] == 'var' and arg is d.args[0]:
                raise Refused(d.where, f'an instance of {d.name} names a type constructor, not a variable')
            kunify(pkind, self.kind_of(arg, scope, syn_show(arg)), d.where, syn_show(arg))
        rigids = {n: TRigid(n, kdefault(k)) for n, k in scope.items()}
        args = [self.to_type(a, rigids) for a in d.args]
        h = head(args[0])
        key = (d.name, h.name)
        if key in self.instances:
            raise Refused(d.where, f'instance {d.name} {h.name} is defined twice; one instance per class and type '
                                   f'keeps every call meaning one thing')
        members = {}
        env = dict(zip(info['rigids'], args))
        for m in d.members:
            if m.name not in info['methods']:
                raise Refused(m.where, f'{m.name} is not a method of {d.name}')
            if m.name in members:
                raise Refused(m.where, f'{m.name} is defined twice in this instance')
            s = info['methods'][m.name]
            members[m.name] = (m, Scheme(list(rigids.values()) + s.rigids, s.given[1:],
                                         subst(s.ty, env), s.ability))
        for mname in info['methods']:
            if mname not in members:
                raise Refused(d.where, f'instance {d.name} {h.name} is missing {mname}')
        self.instances[key] = {'args': args, 'rigids': list(rigids.values()), 'members': members, 'where': d.where,
                               'class': d.name}

    # instance resolution
    def entailed(self, given):
        """Given constraints closed under superclasses."""
        out, todo = [], list(given)
        while todo:
            c, args, w = todo.pop()
            out.append((c, args, w))
            for s in self.classes[c]['supers']:
                todo.append((s, args[:1] + [TMeta() for _ in self.classes[s]['params'][1:]], w))
        return out

    def solve(self, wanted, given, final):
        """Discharge wanted constraints. With final, everything left is an error."""
        rest = []
        closed = self.entailed(given)
        for c, args, w in wanted:
            h = head(args[0])
            if isinstance(h, TRigid):
                for gc, gargs, _ in closed:
                    if gc == c and same_rigid(gargs[0], args[0]):
                        for x, y in zip(gargs[1:], args[1:]):
                            unify(x, y, w)
                        break
                else:
                    raise Refused(w, f'no instance {c} {show(args[0])}: add {c} {show(args[0])} to the signature')
            elif isinstance(h, TCon):
                inst = self.instances.get((c, h.name))
                if not inst:
                    raise Refused(w, f'no instance {c} {show(args[0], False)}')
                fresh = {r: TMeta() for r in inst['rigids']}
                for pattern, arg in zip(inst['args'], args):
                    unify(subst(pattern, fresh), arg, w, f'instance {c} {h.name}: ')
            elif not isinstance(h, TMeta):
                raise Refused(w, f'no instance {c} {show(args[0], False)}')
            elif final:
                raise Refused(w, f'ambiguous: which {c} is meant here? Give the value a type, such as '
                                 f'(x : Option Nat), or use it where the type is known')
            else:
                rest.append((c, args, w))
        return rest

    def check_all(self):
        for name in self.order:
            d = self.defs[name]
            self.check_def(d, self.sigs[name], f'{name}')
        for key, inst in self.instances.items():
            for m, s in inst['members'].values():
                self.check_def(m, s, f'{key[0]} {key[1]}.{m.name}')
        if 'main' not in self.defs:
            raise Refused('program', 'a program needs main : Unit ->{Console} Unit')
        mt = self.sigs['main'].ty
        if not (isinstance(mt, TFun) and same(mt.a, TCon('Unit')) and same(mt.b, TCon('Unit'))) or self.sigs['main'].rigids:
            raise Refused(self.defs['main'].where, 'main : Unit ->{Console} Unit or main : Unit -> Unit')

    def check_def(self, d, s, label):
        env = {}
        ty = s.ty
        locals_ = {}
        params = []
        for p, w in d.params:
            ty = prune(ty)
            if not isinstance(ty, TFun):
                raise Refused(w, f'{label} takes more parameters than its type {show(s.ty)} allows')
            if p in locals_:
                raise Refused(w, f'parameter {p} is named twice')
            local = (p, ty.a)
            locals_[p] = ty.a
            params.append(local)
            ty = ty.b
        if label == 'main' and not d.params:
            ty = prune(s.ty).b
        wanted = []
        prints = []
        self.infer(d.body, locals_, wanted, prints, s)
        unify(ty, d.body.ty, d.body.where, f'{label}: ')
        rest = self.solve(wanted, s.given, False)
        self.solve(rest, s.given, True)
        for node, what in prints:
            t = prune(node.ty)
            if not (isinstance(t, TCon) and t.name in ('Nat', 'Text', 'Bool')):
                raise Refused(node.where, f'{what} Nat, Text or Bool, not {show(t)}')
        d.checked = (s, ty)

    def infer(self, e, locals_, wanted, prints, s):
        t = e.tag
        if t == 'nat':
            e.ty = TCon('Nat')
        elif t == 'text':
            e.ty = TCon('Text')
        elif t == 'bool':
            e.ty = TCon('Bool')
        elif t == 'unit':
            e.ty = TCon('Unit')
        elif t == 'var':
            if e.name in locals_:
                e.ty, e.ref = locals_[e.name], ('local', e.name)
            elif e.name in self.sigs:
                sig = self.sigs[e.name]
                if sig.ability and sig.ability != s.ability:
                    raise Refused(e.where, f'{e.name} needs the {sig.ability} ability in this signature')
                fresh = {r: TMeta() for r in sig.rigids}
                e.ty, e.ref = subst(sig.ty, fresh), ('fun', e.name)
                wanted += [(c, [subst(a, fresh) for a in args], e.where) for c, args, _ in sig.given]
            elif e.name in self.methods:
                cls = self.classes[self.methods[e.name]]
                m = cls['methods'][e.name]
                fresh = {r: TMeta() for r in cls['rigids'] + m.rigids}
                e.ty = subst(m.ty, fresh)
                e.ref = ('method', e.name, [fresh[r] for r in cls['rigids']])
                wanted += [(c, [subst(a, fresh) for a in args], e.where) for c, args, _ in m.given]
            elif e.name == 'showNat':
                e.ty, e.ref = TFun(TCon('Nat'), TCon('Text')), ('builtin', 'showNat')
            elif e.name == 'print':
                if s.ability != 'Console':
                    raise Refused(e.where, 'print needs the Console ability: write ->{Console} in the signature')
                raise Refused(e.where, 'print takes one value: print x')
            else:
                raise Refused(e.where, f'unknown name {e.name}')
        elif t == 'con':
            if e.name not in self.ctors:
                raise Refused(e.where, f'unknown constructor {e.name}')
            params, ctors = self.datas[self.ctors[e.name]]
            fields, _ = ctors[e.name]
            fresh = {r: TMeta() for r in params}
            result = TCon(self.ctors[e.name])
            for p in params:
                result = TApp(result, fresh[p])
            ty = result
            for f in reversed(fields):
                ty = TFun(subst(f, fresh), ty)
            e.ty, e.ref = ty, ('ctor', e.name)
        elif t == 'app':
            if e.head.tag == 'var' and e.head.name == 'print' and e.head.name not in locals_:
                if s.ability != 'Console':
                    raise Refused(e.where, 'print needs the Console ability: write ->{Console} in the signature')
                if len(e.args) != 1:
                    raise Refused(e.where, 'print takes one value')
                self.infer(e.args[0], locals_, wanted, prints, s)
                e.head.ty, e.head.ref = TFun(e.args[0].ty, TCon('Unit')), ('print',)
                e.ty = TCon('Unit')
                prints.append((e.args[0], 'print shows'))
                return e.ty
            self.infer(e.head, locals_, wanted, prints, s)
            ty = e.head.ty
            for a in e.args:
                self.infer(a, locals_, wanted, prints, s)
                result = TMeta()
                unify(ty, TFun(a.ty, result), a.where, 'argument: ')
                ty = result
            e.ty = ty
        elif t == 'lam':
            a = TMeta()
            inner = dict(locals_)
            inner[e.name] = a
            self.infer(e.body, inner, wanted, prints, s)
            e.ty = TFun(a, e.body.ty)
            e.param_ty = a
        elif t == 'let':
            self.infer(e.value, locals_, wanted, prints, s)
            inner = dict(locals_)
            inner[e.name] = e.value.ty
            self.infer(e.body, inner, wanted, prints, s)
            e.ty = e.body.ty
        elif t == 'seq':
            self.infer(e.first, locals_, wanted, prints, s)
            unify(TCon('Unit'), e.first.ty, e.first.where, 'a step before the last one: ')
            self.infer(e.then, locals_, wanted, prints, s)
            e.ty = e.then.ty
        elif t == 'if':
            self.infer(e.cond, locals_, wanted, prints, s)
            unify(TCon('Bool'), e.cond.ty, e.cond.where, 'condition: ')
            self.infer(e.yes, locals_, wanted, prints, s)
            self.infer(e.no, locals_, wanted, prints, s)
            unify(e.yes.ty, e.no.ty, e.no.where, 'both branches have one type: ')
            e.ty = e.yes.ty
        elif t == 'op':
            self.infer(e.left, locals_, wanted, prints, s)
            self.infer(e.right, locals_, wanted, prints, s)
            if e.op in ('+', '-', '*'):
                unify(TCon('Nat'), e.left.ty, e.left.where, f'{e.op}: ')
                unify(TCon('Nat'), e.right.ty, e.right.where, f'{e.op}: ')
                e.ty = TCon('Nat')
            elif e.op == '++':
                unify(TCon('Text'), e.left.ty, e.left.where, '++: ')
                unify(TCon('Text'), e.right.ty, e.right.where, '++: ')
                e.ty = TCon('Text')
            elif e.op == '<':
                unify(TCon('Nat'), e.left.ty, e.left.where, '<: ')
                unify(TCon('Nat'), e.right.ty, e.right.where, '<: ')
                e.ty = TCon('Bool')
            else:
                unify(e.left.ty, e.right.ty, e.right.where, '==: ')
                e.ty = TCon('Bool')
                prints.append((e.left, '== compares'))
        elif t == 'match':
            self.infer(e.scrut, locals_, wanted, prints, s)
            st = prune(e.scrut.ty)
            result = TMeta()
            seen, total = set(), False
            dname = None
            for pat, body in e.arms:
                inner = dict(locals_)
                if pat[0] == 'var':
                    if total:
                        raise Refused(pat[3], 'this arm can never be reached')
                    total = True
                    if pat[1] != '_':
                        inner[pat[1]] = e.scrut.ty
                else:
                    if pat[1] not in self.ctors:
                        raise Refused(pat[3], f'unknown constructor {pat[1]}')
                    if total or pat[1] in seen:
                        raise Refused(pat[3], 'this arm can never be reached')
                    seen.add(pat[1])
                    dname = self.ctors[pat[1]]
                    params, ctors = self.datas[dname]
                    fields, _ = ctors[pat[1]]
                    if len(pat[2]) != len(fields):
                        raise Refused(pat[3], f'{pat[1]} has {len(fields)} field(s), the pattern names {len(pat[2])}')
                    fresh = {r: TMeta() for r in params}
                    whole = TCon(dname)
                    for p in params:
                        whole = TApp(whole, fresh[p])
                    unify(whole, e.scrut.ty, pat[3], 'pattern: ')
                    for (b, bw), f in zip(pat[2], fields):
                        if b != '_':
                            inner[b] = subst(f, fresh)
                self.infer(body, inner, wanted, prints, s)
                unify(result, body.ty, body.where, 'every arm has one type: ')
            if not total:
                missing = [c for c in self.datas[dname][1] if c not in seen]
                if missing:
                    raise Refused(e.where, f'this match does not cover {", ".join(missing)}: every case is handled, '
                                           f'there is no default value')
            e.ty = result
        else:
            raise Refused(e.where, f'cannot check {t}')
        return e.ty


def same_rigid(a, b):
    a, b = prune(a), prune(b)
    if isinstance(a, TRigid) or isinstance(b, TRigid):
        return a is b
    if isinstance(a, TApp) and isinstance(b, TApp):
        return same_rigid(a.f, b.f) and same_rigid(a.a, b.a)
    return same(a, b)


def abilities(syn):
    found = None
    while syn[0] == 'fun':
        found = found or syn[3]
        syn = syn[2]
    return found


def syn_show(syn):
    if syn[0] in ('con', 'var'):
        return syn[1]
    if syn[0] == 'app':
        a = syn_show(syn[2])
        return f'{syn_show(syn[1])} {a if syn[2][0] in ("con", "var") else "(" + a + ")"}'
    return f'{syn_show(syn[1])} -> {syn_show(syn[2])}'


def syn_vars(syn):
    if syn[0] == 'var':
        return [syn[1]]
    if syn[0] == 'con':
        return []
    return syn_vars(syn[1]) + syn_vars(syn[2])


def syn_where(syn):
    return syn[-1]


def mentions(syn, name):
    if syn[0] == 'con':
        return syn[1] == name
    if syn[0] == 'var':
        return False
    return mentions(syn[1], name) or mentions(syn[2], name)


# ---------------------------------------------------------------- lowering to Rattle

# Io a is a reusable description: each run builds a fresh one-shot fiber program and the slot its value lands in.
# The fiber runtime carries u64 between steps; the typed value travels in the slot, so any type can be carried.
IO_GLUE = r"""
type Slot<A> = Arc<Mutex<Option<A>>>;
fn slot<A>(v: Option<A>) -> Slot<A> { Arc::new(Mutex::new(v)) }
fn take<A>(s: &Slot<A>) -> Option<A> { s.lock().unwrap().take() }
fn put<A>(s: &Slot<A>, v: A) -> Io { *s.lock().unwrap() = Some(v); pure(0) }
#[derive(Clone)]
struct D_Io<A>(Arc<dyn Fn() -> (Io, Slot<A>) + Send + Sync>);
#[derive(Clone)]
struct D_Fiber<A>(Fiber, Slot<A>);
fn zio_pure<A: Clone + Send + Sync + 'static>(a: A) -> D_Io<A> { D_Io(Arc::new(move || (pure(0), slot(Some(a.clone()))))) }
fn zio_bind<A: Clone + Send + Sync + 'static, B: Clone + Send + Sync + 'static>(m: D_Io<A>, k: Arc<dyn Fn(A) -> D_Io<B> + Send + Sync>) -> D_Io<B> {
    D_Io(Arc::new(move || {
        let (io, s) = (m.0)();
        let out: Slot<B> = slot(None);
        let o = out.clone();
        let k = k.clone();
        (bind(io, move |_| match take(&s) {
            Some(a) => { let (next, s2) = (k(a).0)(); bind(next, move |_| match take(&s2) { Some(b) => put(&o, b), None => never() }) }
            None => never(),
        }), out)
    }))
}
fn zio_both<A: Clone + Send + Sync + 'static, B: Clone + Send + Sync + 'static, C: Clone + Send + Sync + 'static>(
        g: Arc<dyn Fn(A) -> Arc<dyn Fn(B) -> C + Send + Sync> + Send + Sync>, x: D_Io<A>, y: D_Io<B>) -> D_Io<C> {
    D_Io(Arc::new(move || {
        let ((ia, sa), (ib, sb)) = ((x.0)(), (y.0)());
        let out: Slot<C> = slot(None);
        let o = out.clone();
        let g = g.clone();
        (both(ia, ib, move |_, _| match (take(&sa), take(&sb)) { (Some(a), Some(b)) => put(&o, g(a)(b)), _ => never() }), out)
    }))
}
fn zio_race<A: Clone + Send + Sync + 'static>(x: D_Io<A>, y: D_Io<A>) -> D_Io<A> {
    D_Io(Arc::new(move || {
        let ((ia, sa), (ib, sb)) = ((x.0)(), (y.0)());
        let out: Slot<A> = slot(None);
        let o = out.clone();
        (race(ia, ib, move |side, _| match if side == 0 { take(&sa) } else { take(&sb) } { Some(a) => put(&o, a), None => never() }), out)
    }))
}
fn zio_timeout<A: Clone + Send + Sync + 'static>(ms: usize, x: D_Io<A>) -> D_Io<D_Option<A>> {
    D_Io(Arc::new(move || {
        let (ix, sx) = (x.0)();
        let out: Slot<D_Option<A>> = slot(None);
        let o = out.clone();
        (timeout(ix, Duration::from_millis(ms as u64), move |r| put(&o, match (r, take(&sx)) {
            (Some(_), Some(a)) => D_Option::Some(a), _ => D_Option::None })), out)
    }))
}
fn zio_sleep(ms: usize) -> D_Io<()> { D_Io(Arc::new(move || (sleep(Duration::from_millis(ms as u64)), slot(Some(()))))) }
fn zio_guarantee<A: Clone + Send + Sync + 'static>(x: D_Io<A>, fin: D_Io<()>) -> D_Io<A> {
    D_Io(Arc::new(move || {
        let (ix, sx) = (x.0)();
        let fin = fin.clone();
        (bracket(|| 0, move |_| ix, move |_| (fin.0)().0), sx)
    }))
}
fn zio_print(t: String) -> D_Io<()> {
    D_Io(Arc::new(move || { let t = t.clone(); (delay(move || { println!("{}", t); pure(0) }), slot(Some(()))) }))
}
fn zio_never<A: Clone + Send + Sync + 'static>() -> D_Io<A> { D_Io(Arc::new(|| (never(), slot(None)))) }
fn zio_start<A: Clone + Send + Sync + 'static>(x: D_Io<A>) -> D_Io<D_Fiber<A>> {
    D_Io(Arc::new(move || {
        let (ix, sx) = (x.0)();
        let out: Slot<D_Fiber<A>> = slot(None);
        let o = out.clone();
        (fork(ix, move |h| put(&o, D_Fiber(h, sx))), out)
    }))
}
fn zio_join<A: Clone + Send + Sync + 'static>(f: D_Fiber<A>) -> D_Io<D_Option<A>> {
    D_Io(Arc::new(move || {
        let (h, s) = (f.0.clone(), f.1.clone());
        let out: Slot<D_Option<A>> = slot(None);
        let o = out.clone();
        (join(&h, move |oc| put(&o, match (oc, s.lock().unwrap().clone()) {
            (Outcome::Ok(_), Some(a)) => D_Option::Some(a), _ => D_Option::None })), out)
    }))
}
fn zio_cancel<A: Clone + Send + Sync + 'static>(f: D_Fiber<A>) -> D_Io<()> {
    D_Io(Arc::new(move || (cancel(f.0.clone(), pure(0)), slot(Some(())))))
}
fn zio_run<A: Clone + Send + Sync + 'static>(x: D_Io<A>) -> D_Option<A> {
    let (ix, sx) = (x.0)();
    match run(8, move |_| ix).outcome { Outcome::Ok(_) => match take(&sx) { Some(a) => D_Option::Some(a), None => D_Option::None }, _ => D_Option::None }
}
"""


def fiber_runtime():
    """lang/runtime/fiber/fiber.rt without its comment lines, which describe it in words the safety check looks for."""
    return '\n'.join(l for l in FIBER_RUNTIME.read_text('utf8').splitlines() if not l.lstrip().startswith('//'))


class Lower:
    """Specialise every definition for the concrete types it is used at and print Rattle."""

    def __init__(self, prog):
        self.p = prog
        self.done = {}
        self.queue = []
        self.out = []
        self.n = 0
        self.io = False         # set when the program uses the fiber runtime

    def rust(self, t):
        t = prune(t)
        if isinstance(t, TCon):
            if t.name in ('Nat', 'Text', 'Bool', 'Unit'):
                return {'Nat': 'usize', 'Text': 'String', 'Bool': 'bool', 'Unit': '()'}[t.name]
            return f'D_{t.name}'
        if isinstance(t, TFun):
            return f'Arc<dyn Fn({self.rust(t.a)}) -> {self.rust(t.b)} + Send + Sync>'
        if isinstance(t, TApp):
            h, args = t, []
            while isinstance(prune(h), TApp):
                args.insert(0, prune(h).a)
                h = prune(h).f
            return f'D_{prune(h).name}<{", ".join(self.rust(a) for a in args)}>'
        raise Refused('lowering', f'a type is still unknown here: {show(t)}')

    def fresh(self):
        self.n += 1
        return f'v{self.n}'

    def want(self, kind, key, d, s, concrete):
        """Name of definition d specialised so that its scheme's type equals concrete."""
        env = {}
        if not match_type(s.ty, concrete, env):
            raise Refused(d.where, f'cannot specialise {key} at {show(concrete)}')
        for c, args, _ in s.given:
            a0 = subst(args[0], env)
            hd = head(a0)
            inst = self.p.instances.get((c, hd.name)) if ground(a0) and isinstance(hd, TCon) else None
            ienv = {}
            if inst and match_type(inst['args'][0], a0, ienv):
                for pattern, arg in zip(inst['args'][1:], args[1:]):
                    if isinstance(prune(arg), TRigid) and prune(arg) not in env:
                        env[prune(arg)] = subst(pattern, ienv)
        for r in s.rigids:
            if r not in env:
                env[r] = TCon('Unit')
        sig = (kind, key, self.rust(concrete))
        if sig not in self.done:
            name = re.sub(r'[^A-Za-z0-9_]', '_', f'{kind}_{key}')
            self.done[sig] = f'{name}_{len(self.done)}'
            self.queue.append((self.done[sig], d, s, env))
        return self.done[sig]

    def run(self):
        main = self.p.defs['main']
        self.want('fn', 'main', main, self.p.sigs['main'], self.p.sigs['main'].ty)
        while self.queue:
            self.emit_def(*self.queue.pop(0))
        datas = []
        for name, (params, ctors) in self.p.datas.items():
            gp = [f'T{i}' for i in range(len(params))]
            env = {p: TCon(f'__G{i}') for i, p in enumerate(params)}
            variants = []
            for cname, (fields, rec) in ctors.items():
                fs = [self.rust_generic(subst(f, env)) for f in fields]
                fs = [f'Arc<{f}>' if r else f for f, r in zip(fs, rec)]
                variants.append(f'{cname}({", ".join(fs)})' if fs else cname)
            g = f'<{", ".join(gp)}>' if gp else ''
            datas.append(f'#[derive(Clone)]\nenum D_{name}{g} {{ {", ".join(variants)} }}')
        entry = self.done[('fn', 'main', self.rust(self.p.sigs['main'].ty))]
        # Values are shared with Arc and functions are Send + Sync, so any of them may move to a fiber worker.
        runtime = [fiber_runtime(), IO_GLUE] if self.io else ['use std::sync::Arc;']
        return '\n'.join(['#![dialect(Rust)]', '#![targets("x86_64-linux")]',
                          '#![allow(non_camel_case_types, non_snake_case, unused_variables, dead_code, unused_imports)]']
                         + runtime + [''] + datas + [''] + self.out + [f'fn main() {{ {entry}(()); }}', ''])

    def rust_generic(self, t):
        t = prune(t)
        if isinstance(t, TCon) and t.name.startswith('__G'):
            return 'T' + t.name[3:]
        if isinstance(t, TCon):
            return self.rust(t)
        if isinstance(t, TFun):
            return f'Arc<dyn Fn({self.rust_generic(t.a)}) -> {self.rust_generic(t.b)} + Send + Sync>'
        h, args = t, []
        while isinstance(prune(h), TApp):
            args.insert(0, prune(h).a)
            h = prune(h).f
        return f'D_{prune(h).name}<{", ".join(self.rust_generic(a) for a in args)}>'

    def emit_def(self, name, d, s, env):
        ty = subst(s.ty, env)
        params = []
        scope = {}
        for p, w in d.params:
            ty = prune(ty)
            v = self.fresh()
            scope[p] = v
            params.append(f'{v}: {self.rust(ty.a)}')
            ty = ty.b
        if d is self.p.defs['main']:
            params = ['_unit: ()']
            ty = prune(ty).b
        body = self.expr(d.body, scope, env)
        self.out.append(f'fn {name}({", ".join(params)}) -> {self.rust(ty)} {{\n    {body}\n}}')

    def ty(self, e, env):
        t = subst(e.ty, env)
        if not ground(t):
            raise Refused(e.where, f'the type here is still unknown ({show(t)}): give it a signature')
        return t

    def expr(self, e, scope, env):
        t = e.tag
        if t == 'nat':
            return f'{e.value}usize'
        if t == 'text':
            return 'String::from(' + rust_string(e.value) + ')'
        if t == 'bool':
            return 'true' if e.value else 'false'
        if t == 'unit':
            return '()'
        if t in ('var', 'con'):
            return self.apply(e, [], scope, env)
        if t == 'app':
            if e.head.ref == ('print',):
                return f'println!("{{}}", {self.expr(e.args[0], scope, env)})'
            return self.apply(e.head, e.args, scope, env)
        if t == 'lam':
            ft = self.ty(e, env)
            v = self.fresh()
            inner = dict(scope)
            inner[e.name] = v
            body = self.expr(e.body, inner, env)
            return self.closure([(v, ft.a)], ft.b, body, free(e, scope))
        if t == 'let':
            v = self.fresh()
            value = self.expr(e.value, scope, env)
            inner = dict(scope)
            inner[e.name] = v
            return f'{{ let {v}: {self.rust(self.ty(e.value, env))} = {value}; {self.expr(e.body, inner, env)} }}'
        if t == 'seq':
            return f'{{ {self.expr(e.first, scope, env)}; {self.expr(e.then, scope, env)} }}'
        if t == 'if':
            return f'(if {self.expr(e.cond, scope, env)} {{ {self.expr(e.yes, scope, env)} }} else ' \
                   f'{{ {self.expr(e.no, scope, env)} }})'
        if t == 'op':
            a, b = self.expr(e.left, scope, env), self.expr(e.right, scope, env)
            if e.op == '-':
                return f'({a}).saturating_sub({b})'
            if e.op == '++':
                return f'format!("{{}}{{}}", {a}, {b})'
            if e.op == '==':
                lt = self.ty(e.left, env)
                if not (isinstance(lt, TCon) and lt.name in ('Nat', 'Text', 'Bool', 'Unit')):
                    raise Refused(e.where, f'== compares Nat, Text or Bool, not {show(lt)}')
            return f'({a} {e.op} {b})'
        if t == 'match':
            st = self.ty(e.scrut, env)
            scrut = self.expr(e.scrut, scope, env)
            arms = []
            for pat, body in e.arms:
                inner = dict(scope)
                if pat[0] == 'var':
                    v = self.fresh()
                    if pat[1] != '_':
                        inner[pat[1]] = v
                    arms.append(f'{v} => {{ {self.expr(body, inner, env)} }}')
                    continue
                dname = self.p.ctors[pat[1]]
                params, ctors = self.p.datas[dname]
                fields, rec = ctors[pat[1]]
                binds, unwrap = [], []
                denv = {}
                match_type(self.data_type(dname), st, denv)
                for (b, bw), f, r in zip(pat[2], fields, rec):
                    v = self.fresh()
                    binds.append(v)
                    if b != '_':
                        inner[b] = v
                    if r:
                        unwrap.append(f'let {v}: {self.rust(subst(f, denv))} = (*{v}).clone();')
                pattern = f'D_{dname}::{pat[1]}' + (f'({", ".join(binds)})' if binds else '')
                arms.append(f'{pattern} => {{ {" ".join(unwrap)} {self.expr(body, inner, env)} }}')
            return f'(match {scrut} {{ {", ".join(arms)} }})'
        raise Refused(e.where, f'cannot lower {t}')

    def data_type(self, dname):
        params, _ = self.p.datas[dname]
        t = TCon(dname)
        for p in params:
            t = TApp(t, p)
        return t

    def closure(self, params, result, body, captured):
        """A curried closure over params, each step an Arc<dyn Fn + Send + Sync>; captured locals are cloned in."""
        (v, pt), rest = params[0], params[1:]
        inner = body if not rest else self.closure(rest, result, body, captured + [v])
        rt = result
        for _, t in reversed(rest):
            rt = TFun(t, rt)
        ft = f'Arc<dyn Fn({self.rust(pt)}) -> {self.rust(rt)} + Send + Sync>'
        grab = ' '.join(f'let {c} = {c}.clone();' for c in captured)
        return f'{{ {grab} let r: {ft} = Arc::new(move |{v}: {self.rust(pt)}| -> {self.rust(rt)} {{ {inner} }}); r }}'

    def apply(self, h, args, scope, env):
        whole = self.ty(h, env)
        ref = h.ref
        if ref[0] == 'builtin':
            if not args:
                return self.closure([('n0', TCon('Nat'))], TCon('Text'), 'format!("{}", n0)', [])
            out = f'format!("{{}}", {self.expr(args[0], scope, env)})'
            for a in args[1:]:
                out = f'({out})({self.expr(a, scope, env)})'
            return out
        if ref[0] == 'local':
            out = f'{scope[h.name]}.clone()'
            for a in args:
                out = f'({out})({self.expr(a, scope, env)})'
            return out
        if ref[0] == 'ctor':
            dname = self.p.ctors[h.name]
            fields, rec = self.p.datas[dname][1][h.name]
            target, arity = f'D_{dname}::<{{}}>::{h.name}', len(fields)
            res = whole
            for _ in range(arity):
                res = prune(res).b
            tparams = self.rust(res)
            gen = tparams[tparams.index('<') + 1:-1] if '<' in tparams else ''
            name = f'D_{dname}::<{gen}>::{h.name}' if gen else f'D_{dname}::{h.name}'
            wrap = rec
        elif ref[0] == 'fun' and h.name in self.p.prims:
            self.io = True
            name, arity, wrap = 'zio_' + h.name[2:].lower(), PRIMS[h.name], None
        elif ref[0] == 'fun':
            d, s = self.p.defs[h.name], self.p.sigs[h.name]
            name = self.want('fn', h.name, d, s, whole)
            arity, wrap = len(d.params), None
        elif ref[0] == 'method':
            cls = self.p.methods[h.name]
            args0 = subst(ref[2][0], env)
            hd = head(args0)
            inst = self.p.instances.get((cls, hd.name)) if isinstance(hd, TCon) else None
            if not inst:
                raise Refused(h.where, f'no instance {cls} {show(args0, False)}')
            m, s = inst['members'][h.name]
            name = self.want('inst', f'{cls}_{hd.name}_{h.name}', m, s, whole)
            arity, wrap = len(m.params), None
        else:
            raise Refused(h.where, 'cannot lower this call')
        vals = [self.expr(a, scope, env) for a in args]
        if wrap:
            vals = [f'Arc::new({v})' if i < len(wrap) and wrap[i] else v for i, v in enumerate(vals)]
        if len(vals) >= arity:
            out = f'{name}({", ".join(vals[:arity])})' if arity or ref[0] != 'ctor' else name
            for v in vals[arity:]:
                out = f'({out})({v})'
            return out
        # partial application: bind what is given, close over the rest
        given = []
        lets = []
        for v in vals:
            c = self.fresh()
            lets.append(f'let {c} = {v};')
            given.append(c)
        rest_t = whole
        for _ in vals:
            rest_t = prune(rest_t).b
        params = []
        for _ in range(arity - len(vals)):
            rest_t = prune(rest_t)
            params.append((self.fresh(), rest_t.a))
            rest_t = rest_t.b
        all_args = [f'{c}.clone()' for c in given] + [f'{p}.clone()' for p, _ in params]
        if wrap:
            all_args = [f'Arc::new({v})' if wrap[i] else v for i, v in enumerate(all_args)]
        call = f'{name}({", ".join(all_args)})'
        return f'{{ {" ".join(lets)} {self.closure(params, rest_t, call, given)} }}'


def free(e, scope):
    """Local variables of the enclosing scope used inside e, as their lowered names."""
    names = set()

    def walk(n, bound):
        t = n.tag
        if t == 'var' and n.name in scope and n.name not in bound and getattr(n, 'ref', ('',))[0] == 'local':
            names.add(scope[n.name])
        elif t == 'app':
            walk(n.head, bound)
            for a in n.args:
                walk(a, bound)
        elif t == 'lam':
            walk(n.body, bound | {n.name})
        elif t == 'let':
            walk(n.value, bound)
            walk(n.body, bound | {n.name})
        elif t == 'seq':
            walk(n.first, bound)
            walk(n.then, bound)
        elif t == 'if':
            walk(n.cond, bound), walk(n.yes, bound), walk(n.no, bound)
        elif t == 'op':
            walk(n.left, bound), walk(n.right, bound)
        elif t == 'match':
            walk(n.scrut, bound)
            for pat, body in n.arms:
                names_ = {pat[1]} if pat[0] == 'var' else {b for b, _ in pat[2]}
                walk(body, bound | names_)
    walk(e, set())
    return sorted(names)


def rust_string(s):
    out = '"'
    for ch in s:
        out += {'"': '\\"', '\\': '\\\\', '\n': '\\n', '\t': '\\t', '{': '{', '}': '}'}.get(ch, ch)
    return out + '"'


# ---------------------------------------------------------------- driver

def compile_source(path, prelude=True):
    decls = []
    if prelude:
        for std in (PRELUDE, CONCURRENT):
            decls += Parser(lex(str(std.relative_to(std.parents[3])), std.read_text('utf8'))).program()
    decls += Parser(lex(str(path), Path(path).read_text('utf8'))).program()
    prog = Program()
    prog.load(decls)
    prog.check_all()
    return noenv.emitted(Lower(prog).run())


def build(code, out):
    with tempfile.TemporaryDirectory() as work:
        src = Path(work) / 'main.rt'
        src.write_text(code, encoding='utf8')
        if sys.platform == 'darwin':
            kit = Path(os.environ.get('RZ_HOME', Path.home() / 'Library/Caches/rattle-zen/mac-v2'))
            if not kit.exists():
                subprocess.run(['bash', HERE.parent / 'install-mac-v2.sh', kit], check=True, stdout=2, env=noenv.tools(work))
            subprocess.run([kit / 'rattle-mac', '--app', src, '-o', out], check=True, stdout=2, env=noenv.tools(work))
        else:
            subprocess.run([HERE / 'build-x86.sh', src, out, os.environ['RATTLE_X86_KIT']], check=True, stdout=2, env=noenv.tools(work))


def main(argv):
    import argparse
    cli = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    cli.add_argument('action', choices=['check', 'emit', 'build', 'run'])
    cli.add_argument('source', type=Path)
    cli.add_argument('-o', type=Path)
    args = cli.parse_args(argv)
    try:
        code = compile_source(args.source)
    except Refused as refused:
        print(f'refused: {refused}', file=sys.stderr)
        return 1
    if args.action == 'check':
        print('ok')
        return 0
    if args.action == 'emit':
        print(code, end='')
        return 0
    if args.action == 'build':
        build(code, (args.o or Path('app')).absolute())
        return 0
    with tempfile.TemporaryDirectory() as work:
        exe = Path(work) / 'app'
        build(code, exe)
        return noenv.launch(exe)


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
