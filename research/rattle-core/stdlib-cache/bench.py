"""Rattle with its standard library prebuilt (prebuild.sh) against Rattle from source and Rust, x86-64 Linux.

    ZEN_SCRATCH=<dir> python3 bench.py KIT STD [runs] > linux.json   (rustc on PATH)

For each program and run, in alternating order: a clean dev build, a clean optimised build and a
one-line rebuild by a warm compiler (rustc's incremental cache; rattle build --incremental). Every
executable runs and must print what Rust's prints.
"""
import json, os, statistics, subprocess as sp, sys, tempfile, time
from pathlib import Path

kit, std = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
runs = int(sys.argv[3]) if len(sys.argv) > 3 else 5
LIBS = 'core os access global alloc heap std'.split()
SOURCE = [f'{n}={kit}/library/{n}/src/lib.rt' + ''.join(',' + x for x in LIBS[:i]) for i, n in enumerate(LIBS)]
PREBUILT = [f'{n}={std}/{n}.rti' for n in LIBS]

policy = (Path(__file__).resolve().parents[1] / 'policy.rt').read_text().splitlines()
HEADER = '\n'.join(policy[:2]) + '\n'
folders, on = [], True
for line in policy[2:]:
    if line.startswith('// include '): on = bool({'grant', 'all'} & set(line.split()[2:]))
    elif on: folders.append(line)
large = '\n'.join(f'''fn f{k}(x: u64) -> u64 {{
    let mut a = x ^ {k}u64;
    let mut i = 0u64;
    while i < {k % 13 + 5}u64 {{
        a = a.wrapping_mul(6364136223846793005u64).wrapping_add(i + {k}u64);
        if a & 8u64 == 0u64 {{
            a = a >> 3u64;
        }}
        i = i + 1u64;
    }}
    a
}}''' for k in range(2000)) + '\nfn main() {\n    let mut s = 1u64;\n' + ''.join(f'    s = f{k}(s);\n' for k in range(2000)) + '    println!("{}", s);\n}\n'
JOBS = {'folders': ('\n'.join(folders), '>= 3', lambda n: f'>= {n + 3}',
                    ['grant', '50', '/srv/team/one', '/tmp/zen/one', '/tmp/zen/one/sub', '/tmp/zen/one-more', '/home/worker/.codex', '/srv/team']),
        'large': (large, 'x ^ 1234u64', lambda n: f'x ^ {n * 7919}u64', [])}

def ms(f):
    t = time.perf_counter(); f(); return round((time.perf_counter() - t) * 1000, 1)
def out(exe, args): return sp.check_output([exe, *args], text=True).strip()

def sample(job, lang, n, d):
    code, old, nth, args = JOBS[job]
    a, b = code.replace(old, nth(2 * n + 1)), code.replace(old, nth(2 * n + 2))
    src = d / ('b.rs' if lang == 'rust' else 'b.rt'); exe = d / lang
    put = lambda body: src.write_text(body if lang == 'rust' else HEADER + body)
    libs = PREBUILT if lang == 'rattle-prebuilt' else SOURCE
    def cmd(flags):
        if lang == 'rust': return ['rustc', '-Awarnings', *flags, str(src), '-o', str(exe)]
        return [str(kit / 'rattle'), 'build', '--unproved', *flags, '--crate-name', 'b', '--output', str(exe),
                '--library-crates', ','.join(LIBS), *libs, f'b={src},core,std']
    run = lambda flags: sp.run(cmd(flags), check=True, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
    row, seen = {}, []
    put(a)
    row['clean'] = ms(lambda: run([])); seen.append(out(exe, args))
    row['clean_opt'] = ms(lambda: run(['-C', 'opt-level=3'] if lang == 'rust' else ['-O3'])); seen.append(out(exe, args))
    if lang == 'rust':
        inc = ['-C', f'incremental={d}/inc{n}']
        run(inc); put(b); row['edit'] = ms(lambda: run(inc)); seen.append(out(exe, args))
    else:
        with sp.Popen(cmd(['--incremental']), stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.DEVNULL, text=True) as p:
            def ready():
                s = p.stdout.readline().strip()
                if s != 'ok': raise RuntimeError(f'{lang} incremental: {s!r}')
            ready(); put(b); p.stdin.write('\n'); p.stdin.flush()
            row['edit'] = ms(ready); seen.append(out(exe, args)); p.stdin.close()
    return row, seen

data = dict(compiler='official Rattle x86-64, ' + (std / 'COMPILER').read_text().strip()[:12], host=os.uname().nodename,
            cpu=open('/proc/cpuinfo').read().split('model name')[1].split('\n')[0].strip(': \t'),
            rustc=sp.check_output(['rustc', '-V'], text=True).strip(), units='ms', runs=runs)
langs = ['rust', 'rattle-source', 'rattle-prebuilt']
for job in JOBS:
    res = data[job] = {l: [] for l in langs}
    for n in range(runs):
        for lang in (langs if n % 2 == 0 else langs[::-1]):
            with tempfile.TemporaryDirectory(dir=os.environ['ZEN_SCRATCH']) as d:
                row, seen = sample(job, lang, n, Path(d))
            res.setdefault('outputs', {})[n] = res.get('outputs', {}).get(n) or seen
            assert seen == res['outputs'][n], (job, lang, n, seen, res['outputs'][n])
            res[lang].append(row); print(job, n, lang, row, file=sys.stderr, flush=True)
    res['medians'] = {l: {k: statistics.median(r[k] for r in res[l]) for k in res[l][0]} for l in langs}
print(json.dumps(data, indent=2))
