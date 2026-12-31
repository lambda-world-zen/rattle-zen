# Scripted editor for gaucho lsp on programs of several files, and on one that is lent folders and a program.
#   python3 -I modules.py SERVER EXAMPLES PRELUDE CONCURRENT HOST INTEGERS TEXT
# EXAMPLES is lang/fork/examples. Prints one line per step, exit 0 only when every step holds.
import json, os, select, subprocess, sys, time

server, examples, libs = sys.argv[1], os.path.abspath(sys.argv[2]), sys.argv[3:]
p = subprocess.Popen([server, *libs], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
fails, buf, version = 0, b"", {}

def write(o):
    b = json.dumps({"jsonrpc": "2.0", **o}).encode()
    p.stdin.write(b"Content-Length: %d\r\n\r\n" % len(b) + b); p.stdin.flush()

def read(timeout=60):
    global buf
    end = time.time() + timeout
    while True:
        head, sep, rest = buf.partition(b"\r\n\r\n")
        if sep and len(rest) >= int(head.split(b":")[1]):
            n = int(head.split(b":")[1]); buf = rest[n:]
            return json.loads(rest[:n])
        if not select.select([p.stdout], [], [], max(0, end - time.time()))[0]:
            return None
        b = os.read(p.stdout.fileno(), 65536)
        if not b:
            return None
        buf += b

def check(what, ok, got):
    global fails
    print(f"{what}: {'as expected' if ok else 'differs'}")
    if not ok:
        fails += 1
        print("  got", json.dumps(got)[:700])

def text(name): return open(os.path.join(examples, name), encoding="utf-8").read()
def uri(name): return "file://" + os.path.join(examples, name).replace(" ", "%20")
def said(name):
    """The next diagnostics of this file, which must be for its last version; other files' are passed over."""
    while (r := read(20)) is not None:
        d = r.get("params", {})
        if d.get("uri") == uri(name):
            return d["diagnostics"] if d["version"] == version[name] else r
def answer(i):
    while (r := read()) is not None:
        if r.get("id") == i:
            return r
def start(name, t=None):
    version[name] = 1
    write({"method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri(name), "languageId": "gaucho", "version": 1, "text": text(name) if t is None else t}}})
def edit(name, t):
    version[name] += 1
    write({"method": "textDocument/didChange", "params": {"textDocument": {"uri": uri(name), "version": version[name]}, "contentChanges": [{"text": t}]}})
def one(d, line, words): return isinstance(d, list) and len(d) == 1 and d[0]["range"]["start"]["line"] == line and words in d[0]["message"]

write({"id": 1, "method": "initialize", "params": {"capabilities": {}}}); read()
write({"method": "initialized", "params": {}})

start("modules/ok.gh"); d = said("modules/ok.gh")
check("a program that imports a module checks clean", d == [], d)
start("modules/lib/box.gh"); d, e = said("modules/lib/box.gh"), said("modules/ok.gh")
check("the module itself, which has no main, checks clean, and its program again", d == [] and e == [], [d, e])
box = text("modules/lib/box.gh")
edit("modules/lib/box.gh", box.replace("area)", "size)").replace("area :", "size :").replace("area s", "size s"))
d, e = said("modules/lib/box.gh"), said("modules/ok.gh")
check("a name renamed in the module, not saved: the program that imports it is told where", d == [] and one(e, 0, "lib.box does not export area"), [d, e])
edit("modules/lib/box.gh", box.replace("n * n", 'n * "n"'))
d, e = said("modules/lib/box.gh"), said("modules/ok.gh")
check("a mistake in the module: at its place there, at the import in the program", one(d, 19, "") and one(e, 0, "lib/box.gh:20:"), [d, e])
write({"method": "textDocument/didClose", "params": {"textDocument": {"uri": uri("modules/lib/box.gh")}}})
d = said("modules/ok.gh")
check("the module closed unsaved: the program reads it from the disk again", d == [], d)
start("modules/lib/mistake.gh"); d = said("modules/lib/mistake.gh")
check("a module that imports another finds it from the program's folder", one(d, 5, "mistaken: expected Text, found Nat"), d)
start("modules/missing-file.gh"); d = said("modules/missing-file.gh")
check("an import of a file that is not there", isinstance(d, list) and len(d) == 1 and "there is no readable file" in d[0]["message"], d)
start("modules/leaks-in.gh"); d = said("modules/leaks-in.gh")
check("a name of the program is unknown to its module", isinstance(d, list) and len(d) == 1 and "lib/leaky.gh:" in d[0]["message"], d)

hole = "import lib.box (Box, box, open as opened)\nmain : Unit ->{Console} Unit\nmain = print (opened ?b)\n"
start("modules/hole.gh", hole); d = said("modules/hole.gh")
check("a hole of a module's type is reported at its place", one(d, 2, "?b : Box"), d)
at = {"line": 2, "character": hole.split("\n")[2].index("?b")}
write({"id": 2, "method": "textDocument/completion", "params": {"textDocument": {"uri": uri("modules/hole.gh")}, "position": at}})
r = answer(2)
labels = [i.get("label") for i in (r or {}).get("result") or []]
check("fills asked there use the names the program imported", "box 0" in labels and not any("lib." in l or "od1_" in l for l in labels), r)
inner = box.replace("open b = match b with\n  | Box n -> n", "open b = ?n")
start("modules/lib/box.gh", inner); d = said("modules/lib/box.gh")
check("a hole inside the module itself is reported there", one(d, 11, "?n : Nat"), d)
write({"id": 3, "method": "textDocument/completion", "params": {"textDocument": {"uri": uri("modules/lib/box.gh")}, "position": {"line": 11, "character": 9}}})
r = answer(3); labels = [i.get("label") for i in (r or {}).get("result") or []]
check("and filled with the module's own names", bool(labels) and not any("od1_" in l for l in labels), r)

start("grants/program.gh"); d = said("grants/program.gh")
check("a program that is lent folders and a program checks clean", d == [], d)
start("grants/ungranted.gh"); d = said("grants/ungranted.gh")
check("one that does not say so is refused as gaucho check refuses it", isinstance(d, list) and len(d) == 1 and d[0]["message"] in text("grants/ungranted.out"), d)

write({"id": 9, "method": "shutdown"}); answer(9); write({"method": "exit"})
check("exit 0 after shutdown", p.wait(60) == 0, p.returncode)
print("modules: all as expected" if not fails else f"modules: {fails} differ")
sys.exit(1 if fails else 0)
