"""The same dump from the bootstrap parser (lang/compiler/hkt/rzc.py), to compare with syntax_dump.rs.
   python3 -I syntax_oracle.py FILE..."""
import sys, pathlib
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[3] / 'compiler'))
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[3] / 'compiler' / 'hkt'))
import rzc
rzc.noenv.check = lambda *a: None   # the environment rule is a later pass, not syntax

def w(where):
    return where.split(':', 1)[1] if not where.endswith(':end') else 'end'

def q(s):
    return '"' + s.replace('\\', '\\\\').replace('"', '\\"').replace('\n', '\\n').replace('\t', '\\t') + '"'

def ty(t):
    tag = t[0]
    if tag in ('con', 'var'): return f'({tag} {t[1]}@{w(t[2])})'
    if tag == 'app': return f'(app {ty(t[1])} {ty(t[2])}@{w(t[3])})'
    return f'(fun {ty(t[1])} {ty(t[2])} {t[3] or "-"}@{w(t[4])})'

def kind(k):
    return 'Type' if not isinstance(k, rzc.KArr) else f'(-> {kind(k.a)} {kind(k.b)})'

def scheme(s):
    cons, t = s
    return '(scheme (' + ' '.join(f'({c} {" ".join(ty(a) for a in args)}@{w(at)})' for c, args, at in cons) + f') {ty(t)})'

def pat(p):
    tag = p[0]
    if tag == 'var': return f'(var {p[1]}@{w(p[2])})'
    if tag == 'wild': return f'(_@{w(p[1])})'
    if tag == 'lit': return f'(lit {q(p[1]) if isinstance(p[1], str) else p[1]}@{w(p[2])})'
    if tag == 'con': return f'(con {p[1]} [{" ".join(pat(x) for x in p[2])}]@{w(p[3])})'
    if tag == 'as': return f'(as {p[1]} {pat(p[2])}@{w(p[3])})'
    return f'(or [{" ".join(pat(x) for x in p[1])}]@{w(p[2])})'

def ex(n):
    t, at = n.tag, w(n.where)
    if t == 'nat': return f'(nat {n.value}@{at})'
    if t == 'text': return f'(text {q(n.value)}@{at})'
    if t == 'bool': return f'(bool {str(n.value).lower()}@{at})'
    if t == 'unit': return f'(unit@{at})'
    if t in ('var', 'con'): return f'({t} {n.name}@{at})'
    if t == 'app': return f'(app {ex(n.head)} [{" ".join(ex(a) for a in n.args)}]@{at})'
    if t == 'op': return f'(op {n.op} {ex(n.left)} {ex(n.right)}@{at})'
    if t == 'lam': return f'(lam {n.name} {ex(n.body)}@{at})'
    if t == 'plam': return f'(plam [{" ".join(pat(p) for p in n.pats)}] {ex(n.body)}@{at})'
    if t == 'let': return f'(let {n.name} {ex(n.value)} {ex(n.body)}@{at})'
    if t == 'plet': return f'(plet {pat(n.pat)} {ex(n.value)} {ex(n.body)}@{at})'
    if t == 'if': return f'(if {ex(n.cond)} {ex(n.yes)} {ex(n.no)}@{at})'
    if t == 'pmatch':
        arms = ' '.join(f'(arm {pat(p)} {ex(g) if g is not None else "-"} {ex(b)})' for p, g, b in n.arms)
        return f'(match {ex(n.scrut)} [{arms}]@{at})'
    if t == 'seq': return f'(seq {ex(n.first)} {ex(n.then)}@{at})'
    raise ValueError(t)

def define(d):
    return f'(def {d.name} [{" ".join(pat(p) for p in d.pats)}] {ex(d.body)}@{w(d.where)})'

def decl(d):
    if d.tag == 'sig': return f'(sig {d.name} {scheme(d.scheme)}@{w(d.where)})'
    if d.tag == 'data':
        cs = ' '.join(f'(ctor {n} [{" ".join(ty(f) for f in fs)}]@{w(at)})' for n, fs, at in d.ctors)
        return f'(data {d.name} [{" ".join(d.params)}] [{cs}]@{w(d.where)})'
    if d.tag == 'class':
        ps = ' '.join(f'({v} {kind(k)})' for v, k in d.params)
        ms = ' '.join(f'(method {n} {scheme(s)}@{w(at)})' for n, s, at in d.methods)
        return f'(class {d.name} [{ps}] [{" ".join(d.supers)}] [{ms}]@{w(d.where)})'
    if d.tag == 'instance':
        return f'(instance {d.name} [{" ".join(ty(a) for a in d.args)}] [{" ".join(define(m) for m in d.members)}]@{w(d.where)})'
    return define(d)

for path in sys.argv[1:]:
    print(f'== {path}')
    try:
        for d in rzc.Parser(rzc.lex(path, open(path).read())).program():
            print(decl(d))
    except rzc.Refused as e:
        where, message = str(e).split(': ', 1)
        print(f'refused {w(where)}: {message}')
