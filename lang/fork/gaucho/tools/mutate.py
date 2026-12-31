"""Writes deterministic broken copies of every .rz program in the repository, so the Rust parser's refusals
can be compared with the bootstrap parser's.   python3 -I mutate.py OUT_DIR FILE..."""
import pathlib, random, sys
out, per = pathlib.Path(sys.argv[1]), 12
random.seed(182)
out.mkdir(parents=True, exist_ok=True)
n = 0
for f in sys.argv[2:]:
    s = pathlib.Path(f).read_text()
    for _ in range(per):
        t = list(s); i = random.randrange(len(t)); j = min(len(t), i + random.randint(1, 6)); op = random.random()
        if op < 0.4: del t[i:j]
        elif op < 0.7: t[i:i] = random.choice(['(', ')', '|', '->', ' ', '\n', '  ', '\\\\', '"', '=', '@', '_', ' match x with\n', "'", '99999999999999999999', '{', '}'])
        else: t[i] = random.choice('()|=:,\n {}x9"')
        (out / f'{n:04d}.rz').write_text(''.join(t)); n += 1
print(n)
