#!/usr/bin/env python3
"""Checks the typed core: python3 lang/compiler/core/check.py [--native]

Every example passes the core checker after each pass; every refused program is still refused with its message;
programs whose hidden ability only the core can see are refused; and a pass with a planted bug is caught.
--native also builds and runs the examples and compares their exact output.
"""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from compiler.core import ir, lower, main
from compiler.hkt import rzc
from compiler.inference import TYPE, App, Con, Var

LANG = Path(__file__).resolve().parents[2]
STD = LANG / 'std/typeclass'
HELLO = LANG / 'examples/hello.rz'
EXAMPLES = [(HELLO, 'Hello, Miguel and Franco!\n42\n')] + \
    [(f, f.with_suffix('.out').read_text('utf8')) for f in sorted([*(STD / 'examples').glob('*.rz'), *(LANG / 'compiler/core/examples').glob('*.rz')])]
sys.setrecursionlimit(20000)
bad = 0


def say(ok, what):
    global bad
    bad += not ok
    print('ok   ' if ok else 'FAIL ', what)


def refused(path):
    try:
        main.compile_(path)
    except rzc.Refused as r:
        return str(r)
    return 'accepted'


def broken(module, mono=False):
    try:
        ir.Checker(module, mono).check()
    except ir.Broken as b:
        return str(b)
    return 'accepted'


for f, _ in EXAMPLES:
    main.compile_(f)
    say(True, f'{f.stem}: typed after every pass')
for name in ('effect', 'mixed', 'loops'):
    m = main.compile_(LANG / f'compiler/core/examples/{name}.rz')
    code = lower.Lower(m).run()
    if name == 'loops':
        say(code.count('loop {') == 5, 'loops: the five definitions that end by calling themselves are loops, and sum is not')
    else:
        say('Suspend' not in code and 'Rc<' not in code and code.count('loop {') == 1, f'{name}: one loop, and no effect is built')
for f in sorted((STD / 'refused').glob('*.rz')):
    want = f.read_text('utf8').split('\n', 1)[0].replace('-- expect: ', '')
    say(want in refused(f), f'refused {f.stem}')

HEAD = 'main : Unit ->{Console} Unit\nmain = '
HIDDEN = {
    'a printing function passed where a pure one is promised':
        ('call : (Unit -> Unit) -> Unit\ncall f = f ()\n' + HEAD + 'call (\\u -> print "x")\n', 'uses Console'),
    'a printing function stored in pure data':
        (HEAD + 'print (match Some (\\u -> print "x") with | None -> 1 | Some f -> 2)\n', 'uses Console'),
    'a printing function returned as pure':
        ('later : Unit ->{Console} Unit -> Unit\nlater u = \\v -> print "x"\n' + HEAD + 'later () ()\n', 'uses Console'),
    'a function that calls itself at ever larger types':
        ('data Pair a = Pair a a\ngrow : Nat -> a -> Nat\ngrow n x = if n < 1 then 0 else grow (n - 1) (Pair x x)\n' + HEAD +
         'print (grow 3 1)\n', 'ever larger types'),
}
ALLOWED = ('each : (Nat ->{Console} Unit) -> Nat ->{Console} Unit\neach f n = f n\n' + HEAD + 'each (\\n -> print n) 7\n', '7\n')
with tempfile.TemporaryDirectory() as work:
    for what, (source, want) in HIDDEN.items():
        p = Path(work) / 'hidden.rz'
        p.write_text(source)
        got = refused(p)
        say(want in got, f'refused {what}: {got.split("hidden.rz:", 1)[-1]}')
    p = Path(work) / 'allowed.rz'
    p.write_text(ALLOWED[0])
    got = refused(p)
    say(got == 'accepted', 'accepted: a printing function passed where Console is written')

# A correct module, then one fault at a time, as a wrong pass would leave it.
V, A = Var('a', TYPE), ir.Local('n', ir.NAT)
OPT = ir.Data((V,), {'None': (), 'Some': (V,)})


def module(body, t=ir.NAT, **more):
    return ir.Module({'Bool': ir.BOOLS, 'Option': OPT}, {}, {
        'main': (ir.fun(ir.UNIT, ir.UNIT), ir.Lam(ir.Local('u', ir.UNIT), ir.PURE, ir.Lit(()))), 'x': (t, body), **more})


some = ir.Make('Some', (ir.NAT,), (ir.Lit(1),))
arm = ('Some', (A,), A)
say(broken(module(ir.Case(some, (arm, ('None', (), ir.Lit(0))), None))) == 'accepted', 'the sound module is accepted')
FAULTS = {
    'a match that lost a case': module(ir.Case(some, (arm,), None)),
    'a match with a case twice': module(ir.Case(some, (arm, arm, ('None', (), ir.Lit(0))), None)),
    'None as the value of a Nat': module(ir.Make('None', (ir.NAT,), ())),
    'a null literal': module(ir.Lit(None)),
    'a negative Nat': module(ir.Lit(-1)),
    'a field left out': module(ir.Make('Some', (ir.NAT,), ()), App(Con('Option', ir.Module({'Option': OPT}, {}, {}).con('Option').kind), ir.NAT)),
    'a value used outside its scope': module(A),
    'the wrong type argument': module(ir.Make('Some', (ir.TEXT,), (ir.Lit(1),)), App(ir.Module({'Option': OPT}, {}, {}).con('Option'), ir.TEXT)),
    'a raw pointer type': module(ir.Lit(1), Con('RawPointer')),
    'an operation outside the closed list': module(ir.Prim('readMemory', (ir.Lit(0),))),
    'a hidden ability': module(ir.Lam(A, ir.PURE, ir.Prim('printNat', (A,))), ir.fun(ir.NAT, ir.UNIT)),
    'an unknown definition': module(ir.Global('gone')),
    'Option used without its type': module(ir.Lit(1), ir.Module({'Option': OPT}, {}, {}).con('Option')),
}
for what, m in FAULTS.items():
    say(broken(m) != 'accepted', f'caught {what}: {broken(m)}')
say('left after' in broken(module(ir.TypeLam(V, ir.Lit(1)), ir.Forall(V, ir.NAT)), True) or
    'not a type here' in broken(module(ir.TypeLam(V, ir.Lit(1)), ir.Forall(V, ir.NAT)), True), 'caught a type variable left after specialisation')

if '--native' in sys.argv:
    with tempfile.TemporaryDirectory() as work:
        p = Path(work) / 'allowed.rz'
        p.write_text(ALLOWED[0])
        run = lambda f: subprocess.run([sys.executable, Path(main.__file__), 'run', f], stdout=-1, stderr=-1, encoding='utf8')
        jobs = EXAMPLES + [(p, ALLOWED[1])]
        with ThreadPoolExecutor(2) as pool:
            for (f, want), r in zip(jobs, pool.map(run, [f for f, _ in jobs])):
                say(r.stdout == want, f'{f.stem}: native output exact' + ('' if r.stdout == want else f'\n{r.stdout}{r.stderr[-1500:]}'))
sys.exit(f'{bad} failed' if bad else print('all checks passed'))
