# fusion.py RUST_DIR GAUCHO_DIR: make the two sides' fusion lines comparable, in place, and count them.
# Slots made for a named continuation are numbered in the order each side meets them, so they are renumbered as they
# appear. Jumps are a set. A body the frozen compiler does not fuse, for want of a Rattle type to write, is dropped
# on both sides; whole: is Gaucho's own verdict and is only counted.
import collections, pathlib, re, sys
rust, gaucho = map(pathlib.Path, sys.argv[1:3])
n = collections.Counter(); whole = collections.Counter(); jumps = 0
def tidy(line):
    seen = {}
    line = re.sub(r"\beta\d+#\d+", lambda m: seen.setdefault(m[0], f"eta#{len(seen)}"), line)
    head, _, tail = line.rpartition(" jumps")
    return head + " jumps" + "|".join(sorted(tail.split("|")))
for r in sorted(p for p in rust.rglob("*") if p.is_file()):
    g = gaucho / r.relative_to(rust)
    if not g.is_file(): continue
    a, b = r.read_text().split("\n"), g.read_text().split("\n")
    skip = {l.split(" = ", 1)[0] for l in a if l.startswith("fusion ") and " = not: " in l}
    for f, lines in ((r, a), (g, b)):
        out = []
        for l in lines:
            if l.startswith("whole: "):
                whole["fused" if l.startswith("whole: fused") else "kept unfused"] += 1; continue
            if l.startswith("fusion "):
                if l.split(" = ", 1)[0] in skip:
                    n["dropped" if f == r else ("fused by Gaucho alone" if " = not: " not in l else "refused by both")] += 1; continue
                if f == r:
                    n["compared"] += 1; n["changed by fusion"] += bool(re.search(r"@(ok|err|call):", l)); n["with jumps"] += "|" in l.rpartition(" jumps")[2]
                l = tidy(l) if " = not: " not in l else l
            out.append(l)
        # Each side numbers what main reaches in its own order.
        out = [l for l in out if not l.startswith("fusion ")] + sorted(l for l in out if l.startswith("fusion "))
        f.write_text("\n".join(out))
print("fusion:", dict(n), "whole programs:", dict(whole))
