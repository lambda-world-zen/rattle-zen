"""Core to core. Each pass takes a module and returns a new one; the driver checks every result."""
from compiler.hkt.rzc import Refused
from compiler.inference import App, Con
from .ir import (Broken, Call, Case, Global, Lam, Let, Lit, Local, Make, Module, Prim, Record, Select, TypeCall, TypeLam,
                 parts, put, spine)

DEEPEST = 60


def depth(t):
    return 1 + max(depth(t.head), depth(t.argument)) if isinstance(t, App) else 0


def rebuild(e, go, fresh):
    """e with go applied to its parts; fresh gives each binder its new variable before its body is visited."""
    if isinstance(e, Lam):
        v = fresh(e.var)
        return Lam(v, e.uses, go(e.body))
    if isinstance(e, Call):
        return Call(go(e.head), go(e.argument))
    if isinstance(e, Let):
        value = go(e.value)
        v = fresh(e.var)
        return Let(v, value, go(e.body))
    if isinstance(e, Make):
        return Make(e.ctor, e.types, tuple(go(f) for f in e.fields))
    if isinstance(e, Prim):
        return Prim(e.name, tuple(go(a) for a in e.args))
    if isinstance(e, Case):
        value = go(e.value)
        arms = tuple((c, tuple(fresh(v) for v in vs), go(b)) for c, vs, b in e.arms)
        return Case(value, arms, (fresh(e.default[0]), go(e.default[1])) if e.default else None)
    return e


def specialise(m):
    """One copy of each definition for each set of types and instances it is used with.

    No type variable, class record or run-time lookup is left. Definitions nobody uses are dropped.
    """
    names, queue, out = {}, [], {}
    classes = m.classes

    def is_class(t):
        return isinstance(spine(t)[0], Con) and spine(t)[0].name in classes

    def record(e, tys, dicts):
        """The instance a record expression stands for: (name, types)."""
        if isinstance(e, Local):
            return dicts[e]
        if isinstance(e, Select):
            name, types = record(e.value, tys, dicts)
            return member(name, types, e.member)
        types = []
        while isinstance(e, TypeCall):
            types.insert(0, put(e.type, tys))
            e = e.head
        return e.name, tuple(types)

    def member(name, types, which):
        body, env = m.globals[name][1], {}
        for t in types:
            env[body.var] = t
            body = body.body
        found = body.members[list(classes[body.cls].members).index(which)]
        return record(found, env, {})

    def wanted(name, types, dicts):
        key = name, types, dicts
        if key not in names:
            if any(depth(t) > DEEPEST for t in types):
                raise Refused(name, 'this definition calls itself at ever larger types; the compiler makes one copy for each type')
            names[key] = f'{name}#{len(names)}' if types or dicts else name
            queue.append(key)
        return Global(names[key])

    def walk(e, tys, dicts, vars_):
        go = lambda x: walk(x, tys, dicts, vars_)

        def fresh(v):
            vars_[v] = Local(v.name, put(v.type, tys))
            return vars_[v]
        if isinstance(e, Local):
            return vars_[e]
        if isinstance(e, (Global, Select, TypeCall, Call)):
            args, h = [], e
            while isinstance(h, (TypeCall, Call)):
                args.insert(0, h)
                h = h.head
            if isinstance(h, (Global, Select)):
                name, types = (h.name, ()) if isinstance(h, Global) else record(h, tys, dicts)
                known, t = [], m.globals[name][0]
                for x in types:
                    t = put(t.body, {t.var: x})
                while args and (isinstance(args[0], TypeCall) or is_class(parts(t)[0])):
                    a = args.pop(0)
                    if isinstance(a, TypeCall):
                        types += (put(a.type, tys),)
                        t = put(t.body, {t.var: types[-1]})
                    else:
                        known.append(record(a.argument, tys, dicts))
                        t = parts(t)[1]
                out_ = wanted(name, types, tuple(known))
                for a in args:
                    out_ = Call(out_, go(a.argument))
                return out_
        if isinstance(e, Make):
            return Make(e.ctor, tuple(put(t, tys) for t in e.types), tuple(go(f) for f in e.fields))
        if isinstance(e, (TypeLam, TypeCall, Record)):
            raise Broken('a polymorphic value inside a definition: local generalisation is not lowered yet')
        return rebuild(e, go, fresh)

    wanted('main', (), ())
    while queue:
        key = queue.pop()
        name, types, dicts = key
        t, body = m.globals[name]
        tys, known = {}, {}
        for x in types:
            tys[body.var] = x
            t, body = put(t.body, {t.var: x}), body.body
        for d in dicts:
            known[body.var] = d
            t, body = parts(t)[1], body.body
        out[names[key]] = t, walk(body, tys, known, {})
    return Module(m.datas, {}, out)


def size(e):
    n = [0]

    def go(x):
        n[0] += 1
        return rebuild(x, go, lambda v: v)
    go(e)
    return n[0]


def calls(e):
    found = set()

    def go(x):
        if isinstance(x, Global):
            found.add(x.name)
        return rebuild(x, go, lambda v: v)
    go(e)
    return found


def simplify(m, small=30, rounds=4):
    """Put small definitions in place of their calls, then drop the matches and functions that this settles.

    Arguments are still evaluated once, in order: a function applied to a value becomes a let, and only names,
    literals and functions named once move into the body.
    """
    globals_ = m.globals

    def atom(e):
        return isinstance(e, (Local, Lit)) or isinstance(e, Make) and not e.fields or \
            isinstance(e, Global) and isinstance(globals_[e.name][1], Lam)

    def uses(e, v):
        n = [0]

        def go(x):
            n[0] += x is v
            return rebuild(x, go, lambda w: w)
        go(e)
        return n[0]

    def peel(value, then):
        """let x = (let y = a in b) in c  is  let y = a in let x = b in c: names are unique, so nothing is caught."""
        return Let(value.var, value.value, peel(value.body, then)) if isinstance(value, Let) else then(value)

    # vars_ says what a name now stands for (itself if absent); made says which constructor a local holds
    def walk(e, vars_, made):
        go = lambda x: walk(x, vars_, made)

        def fresh(v):
            vars_[v] = Local(v.name, v.type)
            return vars_[v]
        if isinstance(e, Local):
            return vars_.get(e, e)
        if isinstance(e, Global) and e.name in inline:
            return walk(inline[e.name], {}, {})
        if isinstance(e, Call):
            return peel(go(e.head), lambda f: called(f, go(e.argument), made))
        if isinstance(e, Let):
            return bind(e.var, go(e.value), e.body, vars_, made)
        if isinstance(e, Case):
            return peel(go(e.value), lambda value: case(value, e, vars_, made))
        return rebuild(e, go, fresh)

    def case(value, e, vars_, made):
        known = value if isinstance(value, Make) else made.get(value) if isinstance(value, Local) else None
        if known:
            for c, vs, body in e.arms:
                if c == known.ctor:
                    return binds(list(zip(vs, known.fields)), body, vars_, made)
            return bind(e.default[0], value, e.default[1], vars_, made)

        def arm(vs, body):
            new = [Local(v.name, v.type) for v in vs]
            return new, walk(body, {**vars_, **dict(zip(vs, new))}, made)
        arms = []
        for c, vs, body in e.arms:
            new, body = arm(vs, body)
            arms.append((c, tuple(new), body))
        default = None
        if e.default:
            (v,), body = arm([e.default[0]], e.default[1])
            default = v, body
        return Case(value, tuple(arms), default)

    def bind(v, value, body, vars_, made):
        return peel(value, lambda x: bound(v, x, lambda vs, known: walk(body, vs, known), vars_, made))

    def bound(v, value, rest, vars_, made):
        if atom(value):
            return rest({**vars_, v: value}, made)
        new = Local(v.name, v.type)
        if isinstance(value, Make) and all(atom(f) for f in value.fields):
            made = {**made, new: value}
        return Let(new, value, rest({**vars_, v: new}, made))

    def binds(pairs, body, vars_, made):
        if not pairs:
            return walk(body, vars_, made)
        (v, value), more = pairs[0], pairs[1:]
        return peel(value, lambda x: bound(v, x, lambda vs, known: binds(more, body, vs, known), vars_, made))

    def called(f, a, made):
        # f and a are finished; a function written on the spot becomes a let of its argument
        if not isinstance(f, Lam):
            return Call(f, a)
        return bind(f.var, a, f.body, {}, made)

    def lone(e):
        """Move a function that is named once into the place that names it; drop what nobody names."""
        e = rebuild(e, lone, lambda v: v)
        if isinstance(e, Let) and (isinstance(e.value, Lam) or atom(e.value) or
                                   isinstance(e.value, Make) and all(atom(f) for f in e.value.fields)):
            n = uses(e.body, e.var)
            if n == 0:
                return e.body
            if n == 1 and isinstance(e.value, Lam):
                swap = lambda x: e.value if x is e.var else rebuild(x, swap, lambda v: v)
                return swap(e.body)
        if isinstance(e, Let) and first(e.body) is e.var and uses(e.body, e.var) == 1:
            swap = lambda x: e.value if x is e.var else rebuild(x, swap, lambda v: v)
            return swap(e.body)     # named, then matched at once: nothing is evaluated in between
        return e

    def first(e):
        while isinstance(e, Case):
            e = e.value
        return e

    for _ in range(rounds):
        inline = {}
        for name, (t, body) in globals_.items():
            if name != 'main' and size(body) <= small and not calls(body) & (set(inline) | {name}):
                inline[name] = body
        globals_ = {n: (t, lone(walk(e, {}, {}))) for n, (t, e) in globals_.items()}
        keep, todo = set(), ['main']
        while todo:
            n = todo.pop()
            if n not in keep:
                keep.add(n)
                todo += calls(globals_[n][1])
        globals_ = {n: g for n, g in globals_.items() if n in keep}
    return Module(m.datas, {}, globals_)



def fuse(m):
    """Take a result apart where it is made.

    `match steps k x with | Suspend run -> run ()` builds an effect only to run it. When the arm needs nothing but
    the constructor's fields, the match moves into a copy of the called definition, to each place that gives a
    result; simplify then settles it against the constructor there. A recursive definition that builds one effect a
    step becomes one that runs them, and its last act is to call itself. The call was matched as soon as it returned
    and the arm uses no ability, so nothing changes order.
    """
    from .ir import Checker, fun, text
    out, made, todo = {}, {}, list(m.globals)
    globals_ = dict(m.globals)

    def spread(e):
        args = []
        while isinstance(e, Call):
            args.insert(0, e.argument)
            e = e.head
        return e, args

    def opened(name):
        t, e = globals_[name]
        params, uses = [], []
        while isinstance(e, Lam):
            params.append(e.var)
            uses.append(e.uses)
            t, e = parts(t)[1], e.body
        return params, uses, t, e

    def ends(e):
        """The places that give the result of e."""
        if isinstance(e, Let):
            return ends(e.body)
        if isinstance(e, Case):
            return [x for b in [a[2] for a in e.arms] + ([e.default[1]] if e.default else []) for x in ends(b)]
        return [e]

    def push(e, arms):
        if isinstance(e, Let):
            return Let(e.var, e.value, push(e.body, arms))
        if isinstance(e, Case):
            return Case(e.value, tuple((c, vs, push(b, arms)) for c, vs, b in e.arms),
                        (e.default[0], push(e.default[1], arms)) if e.default else None)
        return Case(e, arms, None)

    def result(arm):
        """The type of an arm that names nothing from outside and uses no ability, or None."""
        check = Checker(Module(m.datas, {}, globals_), True)
        check.at = 'fuse'
        try:
            t, uses = check.term(arm[2], frozenset(), frozenset(arm[1]))
        except Broken:
            return None
        return None if uses else t

    def named(arm):
        """The arm as text with every name replaced by its number, so equal arms share one copy."""
        names = {}

        def fresh(v):
            names[v] = Local(f'n{len(names)}', v.type)
            return names[v]

        def go(e):
            return names[e] if isinstance(e, Local) else rebuild(e, go, fresh)
        vs = [fresh(v) for v in arm[1]]
        return arm[0], len(vs), text(go(arm[2]))

    def walk(e):
        e = rebuild(e, walk, lambda v: v)
        if not isinstance(e, Case) or len(e.arms) != 1 or e.default:
            return e
        h, args = spread(e.value)
        if not isinstance(h, Global) or not args:
            return e
        params, uses, _, body = opened(h.name)
        if len(args) != len(params) or not any(isinstance(x, Make) for x in ends(body)):
            return e
        t = result(e.arms[0])
        if t is None:
            return e
        key = h.name, named(e.arms[0])
        if key not in made:
            if sum(k[0] == h.name for k in made) >= 8:
                return e
            made[key] = f'{h.name}!{len(made)}'
            new = push(body, e.arms)
            for v, u in zip(reversed(params), reversed(uses)):
                new, t = Lam(v, u, new), fun(v.type, t, u)
            globals_[made[key]] = t, new
            todo.append(made[key])
        f = Global(made[key])
        for a in args:
            f = Call(f, a)
        return f

    while todo:
        name = todo.pop(0)
        out[name] = globals_[name][0], walk(globals_[name][1])
    return Module(m.datas, {}, out)
