#!/usr/bin/env python3
"""Write the instances of a checked Rattle Zen program as definitions for Rattle's prover (antt).

    python3 lang/compiler/hkt/model.py [PRELUDE.rz] > specs/Lib.antt

Every data type becomes an antt data type and every instance member a definition named Head_method, for example
Option_map or Effect_bind, with its type taken from the checker. A match on a parameter becomes one equation per
constructor; any other match becomes a helper of its own. The laws in lang/std/typeclass/proof are proved of these
definitions, so an instance that type-checks but breaks a law is refused by the prover, from its own source.
"""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import rzc  # noqa: E402
from rzc import TApp, TCon, TFun, TRigid, prune, subst, match_type, head, Refused  # noqa: E402


class Model:
    def __init__(self, prog):
        self.p, self.out, self.counts = prog, [], {}

    def ty(self, t, top=True):
        t = prune(t)
        if isinstance(t, TCon):
            if t.name == 'Unit':
                return '⊤'
            if t.name in ('Nat', 'Text', 'Bool'):
                raise Refused('model', f'{t.name} is not in the model')
            return t.name
        if isinstance(t, TRigid):
            return t.name
        if isinstance(t, TFun):
            s = f'{self.ty(t.a, False)} → {self.ty(t.b)}'
            return s if top else f'({s})'
        h, args = t, []
        while isinstance(prune(h), TApp):
            args.insert(0, prune(h).a)
            h = prune(h).f
        s = ' '.join([self.ty(h)] + [self.ty(a, False) for a in args])
        return s if top else f'({s})'

    def rigids_of(self, t, acc):
        t = prune(t)
        if isinstance(t, TRigid) and t.name not in acc:
            acc.append(t.name)
        elif isinstance(t, (TApp,)):
            self.rigids_of(t.f, acc), self.rigids_of(t.a, acc)
        elif isinstance(t, TFun):
            self.rigids_of(t.a, acc), self.rigids_of(t.b, acc)
        return acc

    def signature(self, name, t):
        vs = self.rigids_of(t, [])
        binder = f'{{{" ".join(vs)} : Type 0}} → ' if vs else ''
        return f'abbrev pub {name} : {binder}{self.ty(t)}'

    def data(self):
        for name, (params, ctors) in self.p.datas.items():
            ps = ' '.join(f'({p.name} : Type 0)' for p in params)
            whole = ' '.join([name] + [p.name for p in params])
            self.out.append(f'pub data {name}{" " + ps if ps else ""} : Type 0 where')
            for cname, (fields, _) in ctors.items():
                fs = ''.join(f'{self.ty(f, False)} → ' for f in fields)
                self.out.append(f'  {cname} : {fs}{whole}')
            self.out.append('')

    def members(self):
        for (cls, hd), inst in self.p.instances.items():
            for mname, (m, s) in inst['members'].items():
                self.definition(f'{hd}_{mname}', m, s.ty)

    def definition(self, name, d, t):
        params, env, cur = [], {}, t
        for p, _ in d.params:
            cur = prune(cur)
            params.append(p)
            env[p] = cur.a
            cur = cur.b
        self.pending = []
        lines = [self.signature(name, t)]
        body = d.body
        if body.tag == 'match' and body.scrut.tag == 'var' and body.scrut.name in params:
            for pat, arm in self.arms(body):
                args = ' '.join(self.pattern(pat) if p == body.scrut.name else p for p in params)
                inner = dict(env)
                inner.update(self.binders(pat, env[body.scrut.name]))
                lines.append(f'{name} {args} = {self.expr(arm, inner, name)}')
        else:
            lines.append(f'{name} {" ".join(params)} = {self.expr(body, env, name)}'.replace('  ', ' '))
        self.out.extend(self.pending + lines + [''])

    def arms(self, m):
        out = []
        for pat, arm in m.arms:
            if pat[0] == 'var':
                raise Refused(pat[3], 'the model needs one arm per constructor, not a catch-all')
            out.append((pat, arm))
        return out

    def pattern(self, pat):
        names = [b for b, _ in pat[2]]
        return f'({pat[1]} {" ".join(names)})' if names else pat[1]

    def binders(self, pat, scrut_ty):
        dname = self.p.ctors[pat[1]]
        params, ctors = self.p.datas[dname]
        whole = TCon(dname)
        for p in params:
            whole = TApp(whole, p)
        env = {}
        match_type(whole, scrut_ty, env)
        return {b: subst(f, env) for (b, _), f in zip(pat[2], ctors[pat[1]][0])}

    def expr(self, e, env, owner, top=True):
        t = e.tag
        if t == 'unit':
            return 'tt'
        if t == 'var':
            ref = e.ref
            if ref[0] == 'local':
                return e.name
            if ref[0] == 'method':
                return self.method(e)
            if ref[0] == 'fun':
                return f'{e.name}'
            raise Refused(e.where, f'{e.name} is not in the model')
        if t == 'con':
            return e.name
        if t == 'app':
            parts = [self.expr(e.head, env, owner, False)] + [self.expr(a, env, owner, False) for a in e.args]
            s = ' '.join(parts)
            return s if top else f'({s})'
        if t == 'lam':
            inner = dict(env)
            inner[e.name] = e.param_ty
            s = f'λ {e.name}. {self.expr(e.body, inner, owner)}'
            return s if top else f'({s})'
        if t == 'match':
            return self.helper(e, env, owner, top)
        raise Refused(e.where, f'{t} is not in the model')

    def method(self, e):
        cls = self.p.methods[e.name]
        h = head(e.ref[2][0])
        if not isinstance(h, TCon):
            raise Refused(e.where, f'{e.name} at an unknown type is not in the model')
        return f'{h.name}_{e.name}'

    def helper(self, m, env, owner, top):
        """A match on anything but a parameter: a definition of its own, over the locals it uses."""
        self.counts[owner] = self.counts.get(owner, 0) + 1
        name = f'{owner}_case{self.counts[owner]}'
        used = [v for v in env if v in uses(m)]
        t = prune(m.ty)
        scrut_t = prune(m.scrut.ty)
        sig_t = t
        sig_t = TFun(scrut_t, sig_t)
        for v in reversed(used):
            sig_t = TFun(env[v], sig_t)
        saved, self.out = self.out, []
        lines = [self.signature(name, sig_t)]
        for pat, arm in self.arms(m):
            inner = {v: env[v] for v in used}
            inner.update(self.binders(pat, scrut_t))
            lines.append(f'{name} {" ".join(used + [self.pattern(pat)])} = {self.expr(arm, inner, owner)}')
        helper_out = self.out + lines + ['']
        self.out = saved
        self.pending.extend(helper_out)
        s = ' '.join([name] + used + [self.expr(m.scrut, env, owner, False)])
        return s if top else f'({s})'

    def run(self):
        self.pending = []
        self.data()
        for name in self.p.order:
            if name == 'main' or self.p.sigs[name].given:
                continue
            saved = list(self.out)
            try:
                self.definition(name, self.p.defs[name], self.p.sigs[name].ty)
            except Refused:
                self.out = saved
        self.members()
        head_ = ['-- Generated by lang/compiler/hkt/model.py from lang/std/typeclass/prelude.rz. Do not edit: change the',
                 '-- instances in the .rz source and run the generator again.',
                 'from RattleGenerated.Prelude use ⊤', '']
        return '\n'.join(head_ + self.out).rstrip() + '\n'


def uses(e):
    names = set()

    def walk(n):
        if n.tag == 'var' and getattr(n, 'ref', ('',))[0] == 'local':
            names.add(n.name)
        for k in ('head', 'body', 'value', 'first', 'then', 'cond', 'yes', 'no', 'left', 'right', 'scrut'):
            if hasattr(n, k) and isinstance(getattr(n, k), rzc.Node):
                walk(getattr(n, k))
        for a in getattr(n, 'args', []) or []:
            walk(a)
        for _, arm in getattr(n, 'arms', []) or []:
            walk(arm)
    walk(e)
    return names


def main(argv):
    src = Path(argv[0]) if argv else rzc.PRELUDE
    decls = rzc.Parser(rzc.lex(str(src), src.read_text('utf8'))).program()
    decls += rzc.Parser(rzc.lex('main', 'main : Unit ->{Console} Unit\nmain =\n  print 1\n')).program()
    prog = rzc.Program()
    try:
        prog.load(decls)
        prog.check_all()
        sys.stdout.write(Model(prog).run())
    except Refused as refused:
        print(f'refused: {refused}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
