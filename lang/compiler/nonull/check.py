"""Run the real driver. RZ_HOME may select a preinstalled Mac kit."""
import json
from pathlib import Path
from subprocess import run
from tempfile import TemporaryDirectory

here = Path(__file__).resolve().parent
rz = here.parents[1] / 'gaucho'
reject = {
    'print null': 'reserved',
    'let null = 1': 'reserved',
    'print None': 'explicit absence',
    'let x': 'expected let',
    'let x = x': 'unknown binding',
    'print Nothing()': 'fold(',
    'print Nothing(0)': 'explicit Nat',
    'print Some(null)': 'reserved',
    'print Some(0)': 'handle both',
    'print Nothing(Nat) + 1': 'two Nat',
    'print fold(Some(1), lambda n: n)': 'fold(',
    'print fold(0, 2, lambda n: n)': 'requires an Option',
    'print fold(Some(1), "missing", lambda n: n)': 'same type',
    'print fold(Some(1), n, lambda n: n)': 'unknown binding',
    'print fold(Nothing(Nat), 1, lambda n=0: n)': 'one payload',
    'print fold(Some(1), 0, lambda n: n)\nprint n': 'unknown binding',
}
with TemporaryDirectory() as tmp:
    src = Path(tmp) / 'bad.rz'
    for body, why in reject.items():
        src.write_text('main : Unit ->{Console} Unit\n' + body + '\n')
        p = run([rz, 'emit', src], capture_output=True, text=True)
        if p.returncode != 1 or p.stdout or why not in p.stderr or not p.stderr.startswith(str(src) + ':'):
            raise SystemExit(f'{body}: unexpected result {p}')
p = run([rz, 'run', here / 'absence.rz'], stdout=-1, check=True)
if p.stdout != b'0\n99\nmissing\nnull\n2\n':
    raise SystemExit(f'unexpected output {p.stdout!r}')
print(json.dumps(dict(rejections=len(reject), safeNullRejected=True, implicitNullRejected=True,
                      explicitAbsenceAccepted=True)))
