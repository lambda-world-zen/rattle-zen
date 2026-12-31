"""Repositories for the Git reader written in Gaucho: git.py make PACKAGES READER IN | compare IN OUT [quiet]
make: real histories, loose and packed, then the same with bytes changed; the seed's own reader answers every row.
compare: what the Gaucho program wrote for each row beside that answer."""
import collections, hashlib, json, os, pathlib, random, shutil, subprocess, sys, zlib
from concurrent.futures import ThreadPoolExecutor

if sys.argv[1] == 'compare':
    src, out = map(pathlib.Path, sys.argv[2:4])
    want = json.loads((src / 'want').read_text()); same, differ = collections.Counter(), []
    for i, (sort, row, w) in enumerate(want):
        p = out / str(i); got = p.read_text() if p.exists() else 'nothing'
        if got == w or (w == 'stopped' and got.startswith('refused ')): same[sort, got[:2] == 'ok'] += 1
        else: differ.append((sort, row, w[:300], got[:300]))
    if len(sys.argv) > 4: print(len(differ), 'differ'); sys.exit()
    for k in sorted({k for k, _ in same}): print(f'{k}: {same[k, True]} answers and {same[k, False]} refusals the same')
    for d in differ[:12]: print('DIFFERS', *map(repr, d))
    print(f'{len(want)} rows, {len(differ)} differ'); sys.exit(bool(differ))

packages, reader, src = *sys.argv[2:4], pathlib.Path(sys.argv[4])
src.mkdir(parents=True); r = random.Random(636); rows = []


# The same histories, so the same ids and the same damage, every time.
os.environ.update({f'GIT_{w}_DATE': '1700000000 +0000' for w in ['AUTHOR', 'COMMITTER']}, GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL='/dev/null')


def git(repo, *a, give=None):
    return subprocess.run(['git', '-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', '-c', 'commit.gpgsign=false', '-c', 'gc.auto=0', '-c', 'pack.threads=1', *a], check=True, capture_output=True, input=give).stdout.decode().strip()


def history(name, functions, *settings):
    repo = src / name; (repo / 'lib/deep/er').mkdir(parents=True); git(repo, 'init', '-q')
    for i in range(0, len(settings), 2): git(repo, 'config', settings[i], settings[i + 1])
    big = [f'f{i} : Nat -> Nat\nf{i} n = n + {i} -- café line {i}\n' for i in range(functions)]; found = []
    (repo / 'main.gh').write_text('main = print (f1 41)\n'); (repo / 'notes.md').write_text('not Gaucho'); (repo / 'empty.gh').write_text('')
    for v in range(1, 7):
        big[v * 7 % functions] = f'f n = n * {v} -- edited in v{v}\n'
        (repo / 'lib/big.gh').write_text(''.join(big)); (repo / f'lib/deep/er/copy{v}.gh').write_text(''.join(big)); (repo / 'lib/deep/é v.gh').write_text(f'v = {v}\n')
        git(repo, 'add', '-A'); git(repo, 'commit', '-qm', f'v{v}'); found.append((git(repo, 'rev-parse', 'HEAD'), git(repo, 'rev-parse', 'HEAD^{tree}')))
    (repo / 'uncommitted.gh').write_text('broken')
    return found


def packed(name, to, *settings):
    subprocess.run(['git', 'clone', '-q', '--no-local', '--bare', src / name, src / to], check=True)
    git(src / to, *settings, 'repack', '-q', '-a', '-d', '-f', '--depth=50', '--window=50')


def rows_of(sort, repo, versions, cats=()):
    for c, t in versions:
        rows.append((sort, ['list', repo, c, t]))
        for p in cats: rows.append((sort, ['cat', repo, c, t, p]))


paths = ['lib/big.gh', 'lib/deep/er/copy1.gh', 'lib/deep/é v.gh', 'empty.gh', 'main.gh']
bad = ['none.gh', 'lib/none/x.gh', 'main.gh/x.gh', 'notes.md', 'lib//big.gh', '../main.gh', 'lib/deep.gh', './main.gh']
hist = history('hist', 600); packed('hist', 'ofs.git'); packed('hist', 'ref.git', '-c', 'repack.useDeltaBaseOffset=false')
for repo in ['hist', 'ofs.git', 'ref.git']: rows_of(repo, repo, hist, paths)
rows_of('wrong paths', 'ofs.git', hist[:1], bad)
small = history('small', 40); packed('small', 'smallofs.git'); packed('small', 'smallref.git', '-c', 'repack.useDeltaBaseOffset=false')
# Blocks that are not compressed, and a pack beside loose objects with a second pack.
plain = history('plain', 40, 'core.compression', '0'); rows_of('not compressed', 'plain', plain[-1:], paths)
mixed = src / 'mixed'; shutil.copytree(src / 'small', mixed); git(mixed, 'repack', '-q', '-d'); (mixed / 'late.gh').write_text('late = 1\n')
git(mixed, 'add', 'late.gh'); git(mixed, 'commit', '-qm', 'late'); git(mixed, 'repack', '-q', '-d'); (mixed / 'loose.gh').write_text('loose = 2\n')
git(mixed, 'add', 'loose.gh'); git(mixed, 'commit', '-qm', 'loose'); rows_of('two packs and loose', 'mixed', [(git(mixed, 'rev-parse', 'HEAD'), git(mixed, 'rev-parse', 'HEAD^{tree}'))], ['late.gh', 'loose.gh'])
# A long file that compresses badly, links, a name and a file that are not UTF-8, wrong kinds and ids.
odd = src / 'odd'; odd.mkdir(); git(odd, 'init', '-q'); (odd / 'long.gh').write_text(''.join(r.choice('abcdefghijklmnopqrstuvwxyz0123456789 \n') for _ in range(1500000)))
(odd / 'bytes.gh').write_bytes(b'\xff\x00x'); os.symlink('long.gh', odd / 'link.gh'); git(odd, 'add', '-A'); git(odd, 'commit', '-qm', 'odd')
at = (git(odd, 'rev-parse', 'HEAD'), git(odd, 'rev-parse', 'HEAD^{tree}')); subprocess.run(['git', 'clone', '-q', '--no-local', '--bare', odd, src / 'odd.git'], check=True)
for repo in ['odd', 'odd.git']:
    for p in ['long.gh', 'bytes.gh', 'link.gh']: rows.append(('odd files', ['cat', repo, *at, p]))
blob = git(odd, 'rev-parse', 'HEAD:bytes.gh')
for c, t in [(at[1], at[1]), (blob, at[1]), (at[0], hist[0][1]), ('0' * 40, at[1]), ('HEAD', at[1]), (at[0], at[1][:39]), (at[0].upper(), at[1]), (at[0], at[0])]: rows.append(('wrong ids', ['list', 'odd', c, t]))
named = git(odd, 'mktree', '-z', give=b'100644 blob ' + blob.encode() + b'\tx\xff.gh\0'); commit = git(odd, 'commit-tree', named, '-m', 'x'); rows.append(('odd files', ['list', 'odd', commit, named]))
linked = git(odd, 'mktree', give=f'120000 blob {blob}\tl.gh\n160000 commit {at[0]}\tm\n'.encode()); commit = git(odd, 'commit-tree', linked, '-m', 'x'); rows.append(('odd files', ['list', 'odd', commit, linked]))
rows.append(('wrong ids', ['list', 'hist/lib', *hist[0]])); rows.append(('wrong ids', ['list', 'nowhere', *hist[0]]))

# One byte changed, or the file cut short; the changed file is one the row reads.
def damaged(i):
    q = random.Random(i); base = ['small', 'smallofs.git', 'smallref.git', 'smallofs.git', 'smallref.git'][i % 5]; to = f'bad{i}'; shutil.copytree(src / base, src / to)
    c, t = q.choice(small); p = q.choice(paths)
    if base == 'small':
        ids = [c, t, git(src / to, 'rev-parse', f'{c}:{p}'), git(src / to, 'rev-parse', f'{c}:lib')]; k = q.randrange(4); id = ids[k]; f = src / to / '.git/objects' / id[:2] / id[2:]
    else: f = next((src / to / 'objects/pack').glob('*.idx' if i % 10 == 3 else '*.pack'))
    b = bytearray(f.read_bytes()); f.chmod(0o644); how = q.randrange(8)
    if base == 'small' and how == 0:  # another object's bytes under this name
        f.write_bytes(zlib.compress(b'blob 3\0abc'))
    elif base == 'small' and how == 1:  # a header that lies
        whole = zlib.decompress(bytes(b)); n = whole.index(0); f.write_bytes(zlib.compress(q.choice([b'blub 3', b'blob', b'blob x', b'blob 1 2', b'tree 9', b'']) + whole[n:]))
    elif base == 'small' and how == 2: b[-q.randrange(1, 5)] ^= 1 << q.randrange(8); f.write_bytes(b)
    elif how == 3: f.write_bytes(b[:q.randrange(len(b))])
    else:
        for _ in range(q.choice([1, 1, 6])): b[q.randrange(2 if base == 'small' else 0, len(b))] ^= 1 << q.randrange(8)
        f.write_bytes(b)
    return [(f'damaged {"loose" if base == "small" else f.suffix[1:]}', row) for row in (['list', to, c, t], ['cat', to, c, t, p])]


with ThreadPoolExecutor(8) as pool:
    for more in pool.map(damaged, range(200)): rows += more
# Package files, whose repositories stand beside them.
for i, deps in enumerate([[('old', 'ofs.git', hist[0]), ('new', 'ofs.git', hist[5])], [('a', 'mixed', small[2]), ('b', 'ref.git', hist[3]), ('c', 'small', small[5])], [], [('a', 'small', (small[0][0], small[1][1]))], [('a', 'nowhere', small[0])]]):
    (src / f'app{i}').mkdir(); (src / f'app{i}/gaucho.toml').write_text('[package]\nname = "app"\nversion = "1.0.0"\n\n[dependencies]\n' + ''.join(f'{a} = {{ git = "../{g}", commit = "{c}", tree = "{t}" }}\n' for a, g, (c, t) in deps)); rows.append(('locks', ['lock', f'app{i}']))


def seed(row):
    words = [packages, 'manifest', 'lock', f'{row[1]}/gaucho.toml'] if row[0] == 'lock' else [reader, *row]
    p = subprocess.run(words, cwd=src, capture_output=True, timeout=30)
    if p.returncode == 0: return 'ok\n' + (p.stdout.hex() if row[0] == 'cat' else p.stdout.decode())
    said = p.stderr.decode().rstrip('\n')
    return 'refused ' + said.removeprefix('gaucho-manifest: ').removeprefix('gaucho-gitread: ') if p.returncode == 1 else 'stopped'


with ThreadPoolExecutor(8) as pool: said = list(pool.map(lambda x: seed(x[1]), rows))
want = [(sort, row, w) for (sort, row), w in zip(rows, said)]
want.append(('wrong ids', ['list', '../out', *hist[0]], 'refused ../out is outside the folder lent to this program'))
(src / 'want').write_text(json.dumps(want)); (src / 'plan').write_text(''.join('\t'.join([str(i), *row]) + '\n' for i, (_, row, _) in enumerate(want)))
print(f'{len(want)} rows, {sum(w == "stopped" for *_, w in want)} on which the seed\'s reader itself stops')
