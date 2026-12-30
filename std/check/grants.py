"""A random trace for the two grant tables: grants.py > trace. The same trace every time."""
import random
r = random.Random(208)
now, handle, big = 0, 1, 2 ** 64 - 1
for _ in range(30000):
    now += r.choice([0, 0, 0, 1, 5, 40])
    peer, call, o = r.randrange(3), r.randrange(4), r.randrange(5)
    k = r.random()
    if k < .12: print('allow', now, peer, o, r.choice([0, 3, 20, 60]), r.choice([0, 30, 200, 200, big]))
    elif k < .15: print('revoke', now, peer, o)
    elif k < .25: print('close', now, peer, call)
    elif k < .45: print('admit', now, peer, call, r.choice([0, 20, 100, 400, big]), *[f'{r.randrange(5)} {r.choice([1, 9, 30, 100])} {r.choice([0, 10, 100, 100])}' for _ in range(r.choice([0, 1, 1, 2, 3, 4]))])
    elif k < .6: print('issue', now, peer, call); handle += 1
    else: print('read', now, peer, call, max(0, r.randrange(handle, handle * 2 + 2) - handle // 2 if r.random() < .3 else handle - r.randrange(3)), r.choice([0, 0, 1, 4, 20, 40, big]), r.choice([0, 1, 1, 2, 3, 5, 20, 1048576, 1048577]))
