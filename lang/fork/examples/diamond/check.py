"""Exercise shared ancestors without constructing the exponential bootstrap closure."""
import subprocess
import sys
import tempfile
from pathlib import Path

def diamond(n):
    parent = "Functor"
    rows = []
    for i in range(n):
        for tag, supers in [('Left', parent), ('Right', parent), ('Both', f'Left{i}, Right{i}')]:
            rows.append(f"class {tag}{i} (f : Type -> Type) extends {supers}\n  op{tag}{i} : f Nat -> Nat\n")
        parent = f"Both{i}"
    return "\n".join(rows) + f"""
data Two a b = Two a b

twice : ({parent} f, {parent} g) => f Nat -> g Nat -> Two (f Nat) (g Nat)
twice x y = Two (map (\\a -> a + 1) x) (map (\\b -> b + 1) y)

main : Unit ->{{Console}} Unit
main = print 42
"""

with tempfile.TemporaryDirectory(dir=".") as tmp:
    path = Path(tmp) / "diamond.gh"
    for depth in (2, 30):
        path.write_text(diamond(depth))
        result = subprocess.check_output([sys.argv[1], ".", str(path)], timeout=10, text=True)
        if result.splitlines() != [f"== {path}", "ok"]:
            sys.exit(result)
        print(f"{depth} diamonds on two parameters passed")

    # A direct constraint fixes the error type. Last written wins, even
    # when an earlier dictionary would make the program type-check.
    for first, last in [("Text", "Nat"), ("Nat", "Text")]:
        path.write_text(f"""failWith : (MonadError f {first}, MonadError f {last}) => Nat -> f Nat
failWith n = raise n

main : Unit ->{{Console}} Unit
main = print 42
""")
        result = subprocess.check_output([sys.argv[1], ".", str(path)], timeout=10, text=True)
        oracle = subprocess.check_output(
            [sys.executable, "-I", "lang/fork/gaucho/tools/check_oracle.py", str(path)],
            timeout=10, text=True)
        if result != oracle or result.endswith("\nok\n") != (last == "Nat"):
            sys.exit(f"Rust: {result}Bootstrap: {oracle}")
        print(f"selected {last} as the error type")
