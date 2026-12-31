"""Compares what the Gaucho Mach-O reader said with nm, otool and lipo, file by file.
python3 -I compare.py SAID FOLDER"""
import subprocess, sys
said, folder = sys.argv[1], sys.argv[2]
files, cur = {}, None
for line in open(said, encoding="utf-8", errors="replace").read().splitlines():
    word, _, rest = line.partition(" ")
    if word == "file": cur = files.setdefault(rest, {"arch": None, "lib": set(), "defined": set(), "needed": set(), "refused": None})
    elif cur is not None and word in ("lib", "defined", "needed"): cur[word].add(rest)
    elif cur is not None and word in ("arch", "refused"): cur[word] = rest
run = lambda *a: subprocess.run(a, capture_output=True, text=True).stdout
bad = 0
for name in open(f"{folder}/files").read().split():
    got, path = files.get(name), f"{folder}/{name}"
    if name in ("short", "magic", "past"):
        ok = got is not None and got["refused"]
        print(f"{'refused' if ok else 'FAIL not refused'}: damaged {name}{': ' + got['refused'] if ok else ''}"); bad += not ok; continue
    if got is None or got["refused"]: print(f"FAIL {name}: {got and got['refused'] or 'not read'}"); bad += 1; continue
    want = {"arch": run("lipo", "-archs", path).strip(),
            "lib": {l.split()[0] for l in run("otool", "-L", path).splitlines()[1:] if l.strip()} if not name.endswith(".o") else set(),
            "defined": set(run("nm", "-Uj", path).split()), "needed": set(run("nm", "-uj", path).split())}
    wrong = [k for k in want if want[k] != got[k]]
    if wrong:
        bad += 1
        for k in wrong:
            w, g = want[k], got[k]
            print(f"FAIL {name} {k}: " + (f"{g} for {w}" if k == "arch" else f"{len(g - w)} extra {sorted(g - w)[:3]}, {len(w - g)} missing {sorted(w - g)[:3]}"))
    else:
        print(f"same as Apple's tools: {name}, {got['arch']}, {len(got['lib'])} libraries, {len(got['defined'])} defined, {len(got['needed'])} needed")
print("all as expected" if not bad else f"{bad} wrong")
sys.exit(1 if bad else 0)
