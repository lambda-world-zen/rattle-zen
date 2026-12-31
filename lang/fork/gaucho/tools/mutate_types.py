"""Deterministic broken copies that still parse often, for the checker comparison: a name swapped for another
name of the same file, a literal of the other type, a line dropped, a constructor or class swapped.
   python3 -I mutate_types.py OUTDIR FILE...   (seed 1822, 20 copies per file)"""
import random, re, sys, pathlib
out = pathlib.Path(sys.argv[1]); out.mkdir(parents=True, exist_ok=True)
rng = random.Random(1822)
for path in sys.argv[2:]:
    text = pathlib.Path(path).read_text('utf8')
    lines = text.split('\n')
    words = sorted(set(re.findall(r'\b[A-Za-z][A-Za-z0-9_]*\b', text)))
    upper = [w for w in words if w[0].isupper()]
    lower = [w for w in words if w[0].islower() and w not in ('data', 'class', 'instance', 'extends', 'match', 'with', 'if', 'then', 'else', 'let', 'in')]
    stem = path.replace('/', '_')[:-3]
    for n in range(20):
        how = rng.randrange(4)
        new = text
        if how == 0 and len(lower) > 1:
            a, b = rng.sample(lower, 2)
            spots = [m.start() for m in re.finditer(rf'\b{a}\b', text)]
            at = rng.choice(spots)
            new = text[:at] + b + text[at + len(a):]
        elif how == 1 and len(upper) > 1:
            a, b = rng.sample(upper, 2)
            spots = [m.start() for m in re.finditer(rf'\b{a}\b', text)]
            at = rng.choice(spots)
            new = text[:at] + b + text[at + len(a):]
        elif how == 2:
            spots = [m for m in re.finditer(r'\b\d+\b|"[^"\n]*"', text)]
            if spots:
                m = rng.choice(spots)
                new = text[:m.start()] + ('"x"' if m.group()[0].isdigit() else '7') + text[m.end():]
        else:
            body = [i for i, l in enumerate(lines) if l.strip() and not l.lstrip().startswith('--')]
            i = rng.choice(body)
            new = '\n'.join(lines[:i] + lines[i + 1:])
        (out / f'{stem}.{n}.rz').write_text(new, encoding='utf8')
