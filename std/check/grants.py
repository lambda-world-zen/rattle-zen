"""A random trace for the two grant tables: grants.py WITNESS TRACE ANSWERS. The receiver's own table answers as the
trace is made, so most reads use handles that were really given. The same trace every time."""
import random, subprocess, sys
r = random.Random(208)
p = subprocess.Popen([sys.argv[1]], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
rows, answers, given, waiting, now, big = [], [], [], [], 0, 2 ** 64 - 1


def step(*words):
    rows.append(' '.join(map(str, words)))
    p.stdin.write(rows[-1] + '\n'); p.stdin.flush()
    answers.append(p.stdout.readline())
    return answers[-1].split()[:-1]


while len(rows) < 30000:
    now += r.choice([0, 0, 0, 0, 1, 5, 40])
    peer, call, o, k = r.randrange(3), r.randrange(4), r.randrange(5), r.random()
    if k < .12: step('allow', now, peer, o, r.choice([0, 3, 20, 60, 60]), r.choice([0, 30, 200, 200, big]))
    elif k < .13: step('revoke', now, peer, o)
    elif k < .2: step('close', now, peer, call)
    elif k < .35:
        said = step('admit', now, peer, call, r.choice([0, 20, 100, 400, big]), *[f'{r.randrange(5)} {r.choice([1, 9, 30, 100])} {r.choice([0, 10, 100, 100])}' for _ in range(r.choice([0, 1, 1, 2, 3, 4]))])
        if said == ['ok']: waiting.append((peer, call))
    elif k < .5:
        if waiting and r.random() < .8: peer, call = waiting.pop()
        said = step('issue', now, peer, call)
        if said[0] == 'ok': given += [(peer, call, h.split(':')) for h in said[1:]]
    elif given:
        peer, call, (i, size, most, until) = r.choice(given[-6:])
        if r.random() < .05: call = r.randrange(4)
        if r.random() < .05: i = r.choice([0, 1, int(i) + 1, big])
        step('read', now, peer, call, i, r.choice([0, 0, 0, 1, 4, int(size), int(size) + 1, big]), r.choice([0, 1, 1, 1, 2, 3, 5, int(most), int(most) + 1, 8, 9]))
p.stdin.close()
open(sys.argv[2], 'w').write('\n'.join(rows) + '\n'); open(sys.argv[3], 'w').write(''.join(answers))
