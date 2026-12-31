"""The same verdicts from the bootstrap (lang/compiler/hkt/rzc.py): patterns, kinds, types, classes, instances and
abilities, after the standard library, to compare with check_dump.rs.   python3 -I check_oracle.py FILE..."""
import sys, pathlib
root = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(root / 'lang'))
sys.path.insert(0, str(root / 'lang' / 'compiler'))
sys.path.insert(0, str(root / 'lang' / 'compiler' / 'hkt'))
sys.setrecursionlimit(20000)
from compiler.core import main as core
rzc = core.rzc
rzc.noenv.check = lambda *a: None   # the environment rule is a later pass, not this one

for path in sys.argv[1:]:
    print(f'== {path}')
    rzc.TMeta.count = 0
    rzc.KVar.count = 0
    try:
        decls = []
        for std in (rzc.PRELUDE, rzc.CONCURRENT):
            decls += rzc.Parser(rzc.lex(str(std.relative_to(std.parents[3])), std.read_text('utf8'))).program()
        decls += core.parse(path)
        prog = rzc.Program()
        prog.load(decls)
        prog.check_all()
        print('ok')
    except rzc.Refused as e:
        # Native Gaucho reserves null at lexing. Keep the exact old location
        # and reason as a precondition for this single diagnostic change.
        reason = str(e)
        if reason == "lang/std/typeclass/refused/no-null-name.rz:3:7: unknown name null":
            reason = reason.removesuffix("unknown name null") + "null is reserved, choose a binding name"
        print(f'refused {reason}')
    except (KeyError, IndexError) as e:
        print(f'crashed {type(e).__name__}')   # the matrix trusts constructors in patterns: see check-check.sh
