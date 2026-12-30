#!/usr/bin/env python3
"""Rattle Zen through its typed core: python3 lang/compiler/core/main.py check|core|emit|build|run FILE.rz

The program is parsed and its types inferred by compiler/hkt, then elaborated to the typed core. The core is checked
after every pass by a checker that shares no code with the inference. `core --after PASS` prints it.
"""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from compiler import nounsafe, noenv
from compiler.core import ir, lower, passes
from compiler.core.elaborate import Elaborate
from compiler.hkt import rzc

PASSES = [('elaborate', None, False), ('specialise', passes.specialise, True), ('simplify', passes.simplify, True),
          ('fuse', passes.fuse, True), ('settle', passes.simplify, True)]


def parse(path):
    """Tokens and layout from the type-class compiler. A main whose body starts at the margin, as in hello.rz, is a block."""
    toks = rzc.lex(str(path), Path(path).read_text('utf8'))
    text = [t.text for t in toks]
    if text[:2] == ['main', ':'] and not any(a == 'main' and b == '=' for a, b in zip(text, text[1:])):
        end = next(i for i, t in enumerate(toks) if t.kind == 'NEWLINE') + 1
        at = toks[end].where
        new = lambda kind, value='': rzc.Tok(kind, value, at)
        toks[end:-1] = [new('name', 'main'), new('sym', '='), new('NEWLINE'), new('INDENT')] + toks[end:-1] + [new('DEDENT')]
    return rzc.Parser(toks).program()


def front(path):
    """Parse, infer and elaborate."""
    here = rzc.PRELUDE.parents[3]
    decls = parse(rzc.PRELUDE.relative_to(here) if Path.cwd() == here else rzc.PRELUDE) + parse(path)
    prog = rzc.Program()
    prog.load(decls)
    prog.check_all()
    return Elaborate(prog, decls).m


def compile_(path, stop=None):
    module = front(path)
    for name, run, mono in PASSES:
        module = run(module) if run else module
        ir.Checker(module, mono).check()
        if name == stop:
            break
    return module


def build(code, out):
    """The type-class compiler's build, optimised on the Mac too."""
    if sys.platform != 'darwin':
        return rzc.build(code, out)
    kit = Path(os.environ.get('RZ_HOME', Path.home() / 'Library/Caches/rattle-zen/mac-v2'))
    with tempfile.TemporaryDirectory(dir=os.environ.get('ZEN_SCRATCH')) as work:
        if not kit.exists():
            subprocess.run(['bash', rzc.HERE.parent / 'install-mac-v2.sh', kit], check=True, stdout=2, env=noenv.tools(work))
        src = Path(work) / 'main.rt'
        src.write_text(code, encoding='utf8')
        subprocess.run([kit / 'rattle-mac', '--app', src, '-o', out, '-O3'], check=True, stdout=2, env=noenv.tools(work))


def main():
    cli = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    cli.add_argument('action', choices=['check', 'core', 'emit', 'build', 'run'])
    cli.add_argument('source', type=Path)
    cli.add_argument('-o', type=Path, default=Path('app'))
    cli.add_argument('--after', choices=[p[0] for p in PASSES], default='settle')
    cli.add_argument('--timed', type=int, metavar='WARMUPS', help='run main once, WARMUPS times, then five timed times')
    args = cli.parse_args()
    sys.setrecursionlimit(20000)
    try:
        module = compile_(args.source, args.after if args.action == 'core' else None)
    except rzc.Refused as refused:
        sys.exit(f'refused: {refused}')
    except ir.Broken as broken:
        sys.exit(f'internal error, nothing was built: {broken}')
    if args.action in ('check', 'core'):
        print('ok' if args.action == 'check' else ir.dump(module))
        return
    code = lower.Lower(module).run(args.timed)
    nounsafe.emitted(code)
    noenv.emitted(code)
    if args.action == 'emit':
        print(code, end='')
    elif args.action == 'build':
        build(code, args.o.absolute())
    else:
        with tempfile.TemporaryDirectory(dir=os.environ.get('ZEN_SCRATCH')) as work:
            build(code, Path(work) / 'app')
            sys.exit(noenv.launch(Path(work) / 'app'))


if __name__ == '__main__':
    main()
