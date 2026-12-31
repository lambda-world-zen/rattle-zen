"""Exercise lookups across many constructors, including parents declared last."""
from pathlib import Path
import subprocess
import sys
import tempfile

with tempfile.TemporaryDirectory(dir=".") as tmp:
    path = Path(tmp) / "many.gh"
    def check(source, expected):
        path.write_text(source + "\nmain : Unit ->{Console} Unit\nmain = print 42\n")
        result = subprocess.check_output([sys.argv[1], ".", str(path)], text=True, timeout=15)
        if expected not in result or result.endswith("\nok\n") != (expected == "ok"):
            sys.exit(result)
        print(expected)

    classes = """class Parent (f : Type -> Type)
  parent : f Nat -> Nat

class Child (f : Type -> Type) extends Parent
  child : f Nat -> Nat

"""
    ids = range(512)
    data = "".join(f"data Box{i} a = Wrap{i} a\n" for i in ids)
    children = "".join(f"instance Child Box{i}\n  child x = parent x\n\n" for i in ids)
    parents = [f"instance Parent Box{i}\n  parent x = {i}\n\n" for i in ids]
    base = classes + data + "\n" + children
    check(base + "".join(reversed(parents)), "ok")
    check(base + "".join(parents[2:]), "instance Child Box0 needs an instance Parent Box0 first")
    check(base + parents[-1] * 2, "instance Parent Box511 is defined twice")
