"""Exercise the native driver on the former core's examples and refusal cases."""
from pathlib import Path
import subprocess
import tempfile

LANG = Path(__file__).resolve().parents[2]
driver = LANG / 'gaucho'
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
    source = Path(work)/'program.gh'
    failures = []
    for what, (code, reason) in HIDDEN.items():
        source.write_text(code)
        p = subprocess.run([driver, 'check', source], capture_output=True, text=True)
        print(what, p.stderr.strip() or p.stdout.strip())
        if p.returncode != 1 or p.stdout or str(source) not in p.stderr or reason not in p.stderr:
            failures.append(what)
    source.write_text(ALLOWED[0])
    for path in [source, *sorted((LANG/'compiler/core/examples').glob('*.rz')),
                 LANG/'compiler/proof/nonull/programs/defaults.rz']:
        expected = ALLOWED[1].encode() if path == source else path.with_suffix('.out').read_bytes()
        result = subprocess.run([driver, 'run', path], stdout=subprocess.PIPE)
        if result.returncode or result.stdout != expected:
            failures.append(path.name)
        else:
            print('exact', path.name)
    if failures:
        raise SystemExit(f'Unexpected results: {failures}')
