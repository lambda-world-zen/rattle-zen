"""Packages for the Gaucho store beside the seed's own: package.py PACKAGES STORE PRELUDE PROGRAM WORK [quiet]
Real Git repositories with two versions each, package files with random mistakes, damaged locks. Every lock, refusal,
identity and names table is compared with the seed's, and the seed checks a program against the store made here."""
import collections, pathlib, random, shutil, subprocess, sys
from concurrent.futures import ThreadPoolExecutor

packages, store, prelude, program, work = *sys.argv[1:5], pathlib.Path(sys.argv[5])
src, out = work / 'in', work / 'out'
src.mkdir(parents=True); out.mkdir()
r = random.Random(1208)
plan, want = [], {}


def git(repo, *a):
    return subprocess.run(['git', '-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', '-c', 'commit.gpgsign=false', *a], check=True, capture_output=True, text=True).stdout


# Repositories: each version has its files, some in folders, some with spaces, some not Gaucho.
versions = []


def repository(i):
    q, repo = random.Random(i), src / f'lib{i}'
    repo.mkdir(); git(repo, 'init', '-q'); found = []
    names = ['base type.gh', 'b/deep/one.gh', 'b.gh', 'b/a.gh', 'Z.gh', 'é.gh']
    for v in range(2):
        for p in repo.iterdir():
            if p.name != '.git': shutil.rmtree(p) if p.is_dir() else p.unlink()
        files = {}
        for k, name in enumerate(q.sample(names, q.randrange(1, 5))):
            files[name] = f'-- é {q.randrange(3)}\ndata Box{k} a = Pack{k} a' + q.choice(['', f' | Empty{k}', f' | More{k} (Box{k} a) Nat', f' | Both{k} (a -> Text) (Box0 Nat)']) + f'\ndata Same{k} = One{k} | Two{k} Text' + q.choice(['', '\n'])
        if i == 7: files['bad.gh'] = 'x : Nat\nx = 1\n'
        if i == 8: files['bad.gh'] = 'data = \n'
        for name, text in {**files, 'notes.md': 'not Gaucho'}.items():
            (repo / name).parent.mkdir(parents=True, exist_ok=True); (repo / name).write_text(text)
        git(repo, 'add', '-A'); git(repo, 'commit', '-qm', f'v{v}', '--allow-empty')
        found.append((f'../../lib{i}', git(repo, 'rev-parse', 'HEAD').strip(), git(repo, 'rev-parse', 'HEAD^{tree}').strip(), files))
    (repo / 'uncommitted.gh').write_text('broken')
    return found


with ThreadPoolExecutor(8) as pool: versions = list(pool.map(repository, range(12)))


def case(kind, text, deps, lock=None):
    folder = f'c{len(plan)}'
    (src / folder / 'app').mkdir(parents=True)
    (src / folder / 'app/gaucho.toml').write_bytes(text.encode())
    if lock is not None: (src / folder / 'app/gaucho.lock').write_bytes(lock.encode())
    for alias, (_, _, _, files) in deps.items():
        for name, t in files.items():
            p = src / folder / 'sources' / alias / name
            p.parent.mkdir(parents=True, exist_ok=True); p.write_text(t)
    plan.append((kind, folder))
    return folder


def package(deps):
    rows = [f'{a} = {{ git = "{g}", commit = "{c}", tree = "{t}" }}' for a, (g, c, t, _) in deps.items()]
    r.shuffle(rows)
    return '[package]\nname = "app"\nversion = "1.0.0"\n\n[dependencies]\n' + '\n'.join(rows) + '\n'


def seed(*a, cwd):
    p = subprocess.run([packages, *a], cwd=src / cwd, capture_output=True, text=True, timeout=20)
    return p.returncode == 0, p.stdout if p.returncode == 0 else p.stderr.rstrip('\n').removeprefix('gaucho-manifest: ')


sound = [{'old': versions[0][0], 'new': versions[0][1]}, {}]
for _ in range(40):
    chosen = r.sample(range(12), r.randrange(1, 4))
    sound.append({r.choice(['', 'a-', 'z_']) + f'd{i}{"xy"[v]}': versions[i][v] for i in chosen for v in range(2) if r.random() < .8})
locks = []
for deps in sound:
    text = package(deps); f = case('lock', text, deps); ok, said = seed('manifest', 'lock', 'app/gaucho.toml', cwd=f)
    assert ok, said
    want[f] = 'ok\n' + said; locks.append((text, deps, said))

# Mistakes in the package file. The seed goes on to read Git after a file it accepts; here only the file is judged.
swaps = [('git', 'path'), ('"app"', '"App"'), ('1.0.0', '1.00.0'), ('1.0.0', '1.0'), ('1.0.0', '1.0.0.0'), ('1.0.0', '0.10.7'), ('"app"', 'app'), ('"app"', '"a\\\\b"'), ('"app"', '"a\u0085"'), ('"app"', '"app" # fine'),
         ('"app"', '"app" more'), ('name', 'build'), ('name', 'colour'), ('version', 'name'), ('[package]', '[scripts]'), ('[package]', '[tool]'), ('[package]', '[package'), ('[dependencies]', '[package]'),
         ('[dependencies]', '# no section'), ('{', ''), ('}', ''), ('}', '} # fine'), ('}', ', }'), ('}', '} x'), ('commit', 'commit '), ('commit = "', 'commit = "A'), ('tree = "', 'tree = "f'), ('commit', 'tree'),
         ('git = "../../lib0"', 'git = ""'), (', ', ' '), (', ', ',, '), (', ', '\u00a0,\u2003'), ('=', ':'), ('d', 'D'), ('\n', '\r\n'), ('\n\n', '\n   \n#x\n'), ('[dependencies]', ' [ dependencies ] '), ('"', "'"), ('[package]\n', ''), ('name = "app"\n', '')]
asked = []
for n in range(700):
    text, deps, _ = r.choice(locks)
    for _ in range(r.choice([1, 1, 2])):
        if n < 3 * len(swaps): a, b = swaps[n % len(swaps)]
        else: a, b = r.choice(swaps)
        if r.random() < .25:
            i = r.randrange(len(text)); text = r.choice([text[:i] + text[i + 1:], text[:i] + r.choice('"=[]{},.# \nab0é') + text[i:], text[:i]])
        else:
            places = [i for i in range(len(text)) if text.startswith(a, i)]
            if places: i = r.choice(places); text = text[:i] + b + text[i + len(a):]
    asked.append((case('lock', text, deps), deps))


def judge(a):
    f, deps = a; ok, said = seed('manifest', 'lock', 'app/gaucho.toml', cwd=f)
    if ok: judged = {x.split(' ')[1] for x in said.splitlines() if x.startswith('dependency ')} <= set(deps)
    else: judged = said.startswith(('line ', '[package] needs', 'invalid package name', 'invalid version'))
    # Accepted here, but naming a commit the seed cannot find or an alias with no sources handed in: only that it
    # is accepted is compared.
    return f, ('ok\n' + said if ok else 'refused ' + said) if judged else 'ok'


with ThreadPoolExecutor(8) as pool: want.update(pool.map(judge, asked))

# Locks that no longer fit.
damaged = []
for _ in range(300):
    text, deps, lock = r.choice(locks); ls = lock.splitlines(); i = r.randrange(len(ls)); k = r.randrange(5)
    if k == 0: del ls[i]
    elif k == 1: ls.insert(i, ls[i])
    elif k == 2: j = r.randrange(len(ls[i])); ls[i] = ls[i][:j] + 'x' + ls[i][j + 1:]
    elif k == 3: ls.append('source extra')
    damaged.append(case('verify', text, deps, '\n'.join(ls) + '\n'))


def verify(f):
    ok, said = seed('manifest', 'verify', 'app/gaucho.toml', 'app/gaucho.lock', cwd=f)
    return f, 'ok\n' if ok else 'refused ' + said


with ThreadPoolExecutor(8) as pool: want.update(pool.map(verify, damaged))
stores = []
for text, deps, lock in locks + [(t, d, l + 'x\n') for t, d, l in locks[:3]]:
    f = case('store', text, deps, lock); ok, said = seed('rebuild', 'app/gaucho.toml', 'app/gaucho.lock', 'store', cwd=f)
    # The same refusal, which the seed words in two ways.
    want[f] = 'ok\n' if ok else 'refused ' + said.replace('expected data declarations only', 'expected only data declarations')
    if ok: stores.append((f, deps))

(src / 'plan').write_text(''.join(f'{k} {f}\n' for k, f in plan))
ran = subprocess.run([program, src, out], env={}, capture_output=True, text=True)
same, differ = collections.Counter(), []
for kind, f in plan:
    got, w = (out / f / 'said').read_text() if (out / f / 'said').exists() else 'nothing', want[f]
    good = got == w or (kind == 'store' and w == 'ok\n' and got.startswith(w)) or (w == 'ok' and got.startswith('ok\n'))
    if good: same[kind, w[:2] == 'ok'] += 1
    else: differ.append((kind, f, w, got))


def tree(p): return {str(x.relative_to(p)): x.read_bytes() for x in p.rglob('*') if x.is_file()}


# The stores: the same names, identities and bytes. Then the seed reads this one: two versions in one program.
kept = 0
for f, deps in stores:
    a, b = tree(src / f / 'store'), tree(out / f / 'store')
    if a != b: differ.append(('store files', f, sorted(a)[:3], sorted(b)[:3]))
    kept += len(a) - 1
f = stores[0][0]; said = (out / f / 'said').read_text().split('\n', 1)[1]
two = 'not run'
if said and (out / f / 'store/objects').exists():
    d = work / 'two'; d.mkdir()
    (d / 'imports').write_text(''.join(x for x in said.splitlines(True) if x.startswith('import ')))
    (d / 'names').write_text(''.join(x for x in said.splitlines(True) if x.startswith('names ')))
    objects = out / f / 'store/objects'
    lock = subprocess.run([store, 'lock', objects, d / 'imports'], capture_output=True, text=True)
    (d / 'lock').write_text(lock.stdout)
    def check(text):
        (d / 'program.gh').write_text(text)
        p = subprocess.run([store, 'calls', objects, d / 'imports', d / 'lock', '--names', d / 'names', prelude, d / 'program.gh'], capture_output=True, text=True)
        return p.returncode == 0, p.stdout + p.stderr
    both = 'moved : Old_Box0 Nat -> New_Box0 Nat\nmoved x = New_Box0.Pack0 3\n\nmain : Unit ->{Console} Unit\nmain = print "moved"\n'
    ok, first = check(both)
    refused, second = check(both.replace('x = New_Box0.Pack0 3', 'x = x'))
    two = f'{first.strip()!r}; one version given where the other is wanted: {second.strip()!r}'
    if not ok or refused: differ.append(('two versions', f, 'accepted, then refused', two))
if len(sys.argv) > 6:
    print(len(differ), 'differ')
    sys.exit()
print(ran.stdout.strip() or ran.stderr)
for k in sorted({k for k, _ in same}): print(f'{k}: {same[k, True]} answers and {same[k, False]} refusals the same')
print(f'{len(stores)} stores, {kept} objects, two versions: {two}')
for d in differ[:20]: print('DIFFERS', *map(lambda x: repr(x)[:400], d))
print(f'{len(plan)} packages, {len(differ)} differ')
sys.exit(bool(differ))
