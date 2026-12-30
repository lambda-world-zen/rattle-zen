"""Cases for the Gaucho store beside the seed's own: check.py WITNESS PROGRAM WORK [quiet]
Writes the cases, runs both, compares every answer and refusal word for word. The same cases every time."""
import collections, hashlib, pathlib, random, subprocess, sys
from concurrent.futures import ThreadPoolExecutor

witness, program, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3])
src, out = work / 'in', work / 'out'
objects = src / 'objects'
objects.mkdir(parents=True); out.mkdir()
r = random.Random(208)
plan, files = [], 0


def file(text):
    global files
    files += 1
    (src / f'f{files}').write_bytes(text.encode())
    return f'f{files}'


def add(*words):
    plan.append(words)


def put(b):
    h = hashlib.sha256(b).hexdigest()
    (objects / h).write_bytes(b)
    return h


# Data types: random declarations that reach each other, with every form of field.
prims = ['Nat', 'Text', 'Bool', 'Unit']


def ty(names, params, depth=0):
    k = r.random()
    if depth > 3 or k < .3: return r.choice(prims)
    if k < .5 and params: return r.choice(params)
    if k < .8:
        n = r.choice(list(names))
        return '(' + ' '.join([n] + [ty(names, params, depth + 1) for _ in range(names[n])]) + ')'
    arrow = '->' + r.choice(['', '', '{Console}', '{Console, Grant}', '{Grant, Console}'])
    return f'({ty(names, params, depth + 1)} {arrow} {ty(names, params, depth + 1)})'


sources = ['data Choice a = Left a | Right a', 'data A = One B\ndata B = Two A | Stop Text', 'data A a = Bad b', 'data A = Left\ndata B = Left',
           'data Pair = Both A B\ndata A = One Nat\ndata B = Two Nat', 'x : Nat\nx = 1', 'data', 'data Other = B (List Nat', '']
for _ in range(60):
    names = {f'T{i}': r.randrange(3) for i in range(r.randrange(1, 6))}
    rows = []
    for n, k in names.items():
        ps = 'abc'[:k]
        ctors = [' '.join([f'{n}{c}'] + [ty(names, list(ps)) for _ in range(r.randrange(4))]) for c in 'PQRS'[:r.randrange(1, 5)]]
        rows.append(f"data {' '.join([n, *ps])} = {' | '.join(ctors)}")
    sources.append('\n'.join(rows) + '\n')
asked = []
for s in sources:
    f = file(s)
    for root in ['A', 'B', 'Choice', 'T0', 'T1', 'T4', 'Missing']: add('type', f, root)
    for c in ['Left', 'Right', 'One', 'T0P', 'T1Q', 'T3S']: add('ctor', f, c)
    asked += [(f, root) for root in ['A', 'Choice', 'Pair', 'T0', 'T1', 'T2']]
with ThreadPoolExecutor(8) as pool:
    made = list(pool.map(lambda a: subprocess.run([witness, 'data', src / a[0], a[1]], capture_output=True), asked))
ids = sorted({put(p.stdout) for p in made if p.returncode == 0 and max(p.stdout) < 128})
for i in ids: add('decode', i[:r.choice([12, 20, 64])])
for _ in range(80): add('merge', *[r.choice(ids)[:16] for _ in range(r.randrange(1, 5))])


# Objects with a few bytes changed, stored under their own new names: refused for what is wrong inside them.
def n(x): return x.to_bytes(8, 'big')


head = b'gaucho-data-v1\0'
one = head + n(0) + n(0) + n(1) + n(1)
bad = [b'wrong', head + n(1), head, one + b'v' + n(0), one + b'd' + n(2), one + b'd' + n(1), one + b'x', one + b'a' * 1000, one + b'p' + n(4) + b'Nat\n',
       one + b'p' + n(1 << 56), head + n(0) + n(1 << 40) + n(1), head + n(0) + n(0) + n(0), head + n(0) + n(0) + n(1) + n(1 << 16)]
for _ in range(700):
    b = bytearray((objects / r.choice(ids)).read_bytes())
    for _ in range(r.randrange(1, 3)):
        i = r.randrange(len(b)); k = r.random()
        if k < .5: b[i] = r.choice([0, 1, 2, 3, 97, 98, 100, 102, 112, 118, 127, r.randrange(128)])
        elif k < .7 and len(b) > 9: del b[i:i + r.randrange(1, 9)]
        elif k < .9: b[i:i] = bytes(r.randrange(4) for _ in range(r.randrange(1, 9)))
        else: b = b[:i + 1]
    bad.append(bytes(b))
for b in bad: add('decode', put(b))

# Imports and locks.
damaged = hashlib.sha256(b'other').hexdigest(); (objects / damaged).write_bytes(b'altered')
linked = hashlib.sha256(b'linked').hexdigest(); (objects / linked).symlink_to(objects / ids[0])
folder = hashlib.sha256(b'folder').hexdigest(); (objects / folder).mkdir()
(objects / 'notes').write_text('not an object')
every = sorted(p.name for p in objects.iterdir() if len(p.name) == 64)
rows = [f'import a = #{ids[0][:16]}', f'  import  b.c =  #{ids[1]}  -- newer', '', '-- only a comment', f'import old_1 = #{ids[2][:20]}\r', f"import z' = #{ids[0]}",
        'import a = #', 'import a = #XYZ', 'import A = #ab', 'import a..b = #ab', 'import 1a = #ab', 'import a ab', 'imports a = #ab', 'import a = ab', 'import = #ab',
        f'import d = #{damaged}', f'import l = #{linked}', f'import f = #{folder}', 'import few = #' + every[0][0], 'import none = #' + '0' * 63, 'import long = #' + 'a' * 65,
        'import é = #ab', '\u00a0import q = #' + ids[3], 'import b.c2 = #' + ids[4][:9]]
for row in rows: add('lock', file(row)); add('lock', file(rows[0] + '\n' + row + '\n'))
good = []
for _ in range(60):
    f = file('\n'.join(r.sample(rows[:6] + rows[-2:], r.randrange(1, 8))))
    add('lock', f)
    p = subprocess.run([witness, 'lock', objects, src / f], capture_output=True, text=True)
    if p.returncode == 0: good.append((f, p.stdout))
for f, text in good:
    add('verify', f, file(text))
    ls = text.splitlines()
    for _ in range(4):
        m = list(ls); i = r.randrange(len(m)); k = r.randrange(6)
        if k == 0: del m[i]
        elif k == 1: m.append(m[i])
        elif k == 2: m[i] = m[i][:-1]
        elif k == 3: m.append('new ' + ids[5])
        elif k == 4: m[i] = m[i].split(' ')[0] + ' ' + r.choice([ids[6], damaged, linked, folder, 'b' * 64])
        else: m[i] = m[i].replace(' ', '')
        add('verify', f, file('\n'.join(m)))


# Snapshots.
def snapshot():
    keys = [f'k{i}' for i in range(r.randrange(1, 14))]
    return {k: (hashlib.sha256(str(r.randrange(40)).encode()).hexdigest(), [f'k{r.randrange(15)}' for _ in range(r.randrange(4))]) for k in keys}


def told(g):
    rows = [' '.join([k, h, *c]) for k, (h, c) in g.items()]
    r.shuffle(rows)
    return r.choice(['\n', '\r\n', '\n\n']).join(rows)


for _ in range(150):
    a = snapshot(); b = dict(a)
    for _ in range(r.randrange(4)):
        k = r.choice(list(a)); c = r.randrange(4)
        if c == 0: b.pop(k, None)
        elif c == 1: b[k] = (hashlib.sha256(b'new').hexdigest(), a[k][1])
        elif c == 2: b[k] = (a[k][0], a[k][1] + ['k1'])
        else: b[f'n{r.randrange(3)}'] = (a[k][0], [k])
    add('invalidate', file(told(a)), file(told(b)))
h = hashlib.sha256(b'').hexdigest()
for t in ['step bogus', f'a {h}\na {h}', f'a {h.upper()}', 'a', f'\ta\u2003{h}\u3000b  c ', f'a {h}\n\n\nb {h[:-1]}']: add('invalidate', file(t), file(f'a {h}'))
puts = [file(t) for t in ['', 'one object', 'é\nthree\n']]
for f in puts: add('put', f); add('put', f)

(src / 'plan').write_text(''.join(' '.join(c) + '\n' for c in plan))


def expected(c):
    kind, *a = c
    if kind == 'put': return 'ok\n' + hashlib.sha256((src / a[0]).read_bytes()).hexdigest() + '\n'
    run = {'type': ['data', *a], 'ctor': ['data', a[0], '--ctor', a[-1]], 'decode': ['data', '--decode', 'objects', *a], 'merge': ['data', '--merge', 'objects', *a],
           'lock': ['lock', 'objects', *a], 'verify': ['verify', 'objects', *a], 'invalidate': ['invalidate', *a]}[kind]
    p = subprocess.run([witness, *run], cwd=src, capture_output=True)
    return 'ok\n' + p.stdout.decode() if p.returncode == 0 else 'refused ' + p.stderr.decode().removesuffix('\n')


with ThreadPoolExecutor(8) as pool: want = list(pool.map(expected, plan))
said = subprocess.run([program, src, out], env={}, capture_output=True, text=True)
same, differ, reasons, later = collections.Counter(), [], collections.Counter(), 0
# Refusals of a badly declared type are the checker's, which the store does not do: counted, not compared.
checker = ['is not used by any constructor', 'is not a parameter of this data type', 'is defined twice', 'unknown type', 'has kind', 'expects', 'type argument']
for i, (c, w) in enumerate(zip(plan, want)):
    got = (out / str(i)).read_bytes().decode() if (out / str(i)).exists() else 'nothing'
    if got == w: same[c[0], w[:2] == 'ok'] += 1
    elif c[0] in ('type', 'ctor', 'decode') and w.startswith('refused') and any(x in w for x in checker): later += 1
    else: differ.append((c, w, got))
if len(sys.argv) > 4:
    print(len(differ), 'differ')
    sys.exit()
print(said.stdout.strip() or said.stderr)
for f in puts:
    b = (src / f).read_bytes()
    assert (out / 'stored' / hashlib.sha256(b).hexdigest()).read_bytes() == b
for k in sorted({k for k, _ in same}): print(f'{k}: {same[k, True]} answers and {same[k, False]} refusals the same')
for c, w, g in differ: reasons[c[0], w[:90], g[:90]] += 1
for k, v in reasons.most_common(25): print('DIFFERS', v, *map(repr, k))
print(f'{len(plan)} cases, {len(differ)} differ, {later} badly declared types left to the checker')
sys.exit(bool(differ))
