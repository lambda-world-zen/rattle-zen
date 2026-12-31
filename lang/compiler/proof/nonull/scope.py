"""Check the native proof projection against the model and require the Io refusal."""
import subprocess, tempfile
import dataclasses, json, re, sys
from pathlib import Path

here = Path(__file__).resolve().parent
lang = here.parents[2]
sys.path.insert(0, str(here))
sys.setrecursionlimit(20000)
import native as ir  # noqa: E402

# Each core form, and the model's form it is.
COVERED = {'Local': 'var', 'Global': 'glob', 'Lit': 'lit, text, unit', 'Lam': 'lam', 'Call': 'app', 'Let': 'tlet',
           'Make': 'make (True and False: yes, no)', 'Case': 'tcase (on Bool: tif)', 'Prim': 'prim'}
ERASED = set()


def forms():
    """The term classes of native.py: those between Local and Graph."""
    text = (here / 'native.py').read_text('utf8')
    body = text[text.index('class Local:'):text.index('class Graph:')]
    return set(re.findall(r'^class (\w+)', body, re.M))


def operations():
    text = (here / 'specs/Lib.antt').read_text('utf8')
    return set(re.findall(r'^apply (\w+) vs = ', text, re.M))


def walk(x, seen, prims):
    if dataclasses.is_dataclass(x) and not isinstance(x, type):
        name = type(x).__name__
        if name in COVERED or name in ERASED:
            seen.add(name)
        if isinstance(x, ir.Prim):
            prims.add(x.name)
        for f in dataclasses.fields(x):
            walk(getattr(x, f.name), seen, prims)
    elif isinstance(x, (tuple, list, frozenset, set)):
        for y in x:
            walk(y, seen, prims)
    elif isinstance(x, dict):
        for y in x.values():
            walk(y, seen, prims)


CONTROL = lang / 'examples/concurrent.rz'


def used(exe, program):
    seen, prims = set(), set()
    module, evidence = ir.project(exe, program)
    for t, body in module.globals.values():
        walk(body, seen, prims)
    return seen, prims, evidence


def control(exe):
    try:
        ir.export(exe, CONTROL)
    except subprocess.CalledProcessError as e:
        reason = e.stderr.strip()
        return {'program': str(CONTROL.relative_to(lang.parent)), 'reason': reason}, (
            e.returncode == 1 and reason == 'Error: "Io outside sequential proof"' and not e.stdout)
    return {'program': str(CONTROL)}, False


def main_():
    args = sys.argv[1:]
    proved = '--proved' in args
    programs = [Path(a) for a in args if a != '--proved'] or ir.programs()
    problems = []
    unknown = forms() - set(COVERED) - ERASED
    if unknown:
        problems.append('term forms the model does not have: ' + ', '.join(sorted(unknown)))
    missing = set(ir.PRIMS) - operations()
    if missing:
        problems.append('primitives the model does not have: ' + ', '.join(sorted(missing)))
    extra = operations() - set(ir.PRIMS)
    if extra:
        problems.append('model operations the compiler lacks: ' + ', '.join(sorted(extra)))
    seen, prims = set(), set()
    tmp = tempfile.TemporaryDirectory()
    exe = Path(tmp.name) / 'export'
    subprocess.run([here / 'export.sh', exe], check=True)
    exports = {}
    for p in programs:
        try:
            s, q, exports[p.stem] = used(exe, p)
        except subprocess.CalledProcessError as e:
            problems.append(f'{p}: {e.stderr.strip()}')
            continue
        seen |= s
        prims |= q
    ctl, caught = control(exe)
    if not caught:
        problems.append('control: ' + ctl['program'] + ' uses no fiber operation the check catches')
    outside = prims - operations()
    if outside:
        problems.append('operations outside the model: ' + ', '.join(sorted(outside)))
    left = seen & ERASED
    if left:
        problems.append('left after specialisation: ' + ', '.join(sorted(left)))
    out = {'exports': exports, 'noNullProved': proved and not problems, 'proverAccepted': proved, 'problems': problems,
           'forms': sorted(COVERED), 'erasedBySpecialisation': sorted(ERASED), 'primitives': sorted(ir.PRIMS),
           'programs': [str(p.relative_to(lang.parent)) if p.is_absolute() else str(p) for p in programs],
           'formsSeen': sorted(seen), 'primitivesSeen': sorted(prims), 'fiberControl': ctl,
           'notCovered': ['lowering from the core to Rattle', 'the back end and its representation of values',
                          'the runtime', 'the host process', 'all Io and fiber primitives']}
    print(json.dumps(out))
    return 0 if not problems else 1


if __name__ == '__main__':
    sys.exit(main_())
