# A scripted editor session against the native language server: python3 session.py LSP chain.gh
# Open a program with a hole, ask completion and code actions there, fill it, then make a type mistake, shut down.
import json, subprocess, sys
one = sys.argv[1]
doc = open(sys.argv[2]).read()
uri = "file:///w/chain.gh"
def frame(o):
    b = json.dumps(o).encode(); return b"Content-Length: %d\r\n\r\n" % len(b) + b
line = next(i for i, l in enumerate(doc.split("\n")) if "?h" in l); col = doc.split("\n")[line].index("?h") + 1
msgs = [
 {"jsonrpc":"2.0","id":1,"method":"initialize","params":{}},
 {"jsonrpc":"2.0","method":"initialized","params":{}},
 {"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"gaucho","version":1,"text":doc}}},
 {"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{"textDocument":{"uri":uri},"position":{"line":line,"character":col}}},
 {"jsonrpc":"2.0","id":4,"method":"textDocument/codeAction","params":{"textDocument":{"uri":uri},"range":{"start":{"line":line,"character":col},"end":{"line":line,"character":col}},"context":{"diagnostics":[]}}},
 {"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":2},"contentChanges":[{"range":{"start":{"line":line,"character":col-1},"end":{"line":line,"character":col+1}},"text":"bind (map showNat fetch) save"}]}},
 {"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":3},"contentChanges":[{"range":{"start":{"line":line,"character":col-1},"end":{"line":line,"character":col-1}},"text":"save 3 "}]}},
 {"jsonrpc":"2.0","id":3,"method":"shutdown"},
 {"jsonrpc":"2.0","method":"exit"}]
data = b"".join(frame(m) for m in msgs)
p = subprocess.run([one, "--input"], input=data, capture_output=True, timeout=600, env={})
out = p.stdout; got = []
while out:
    h, _, rest = out.partition(b"\r\n\r\n"); n = int(h.split(b":")[1]); got.append(json.loads(rest[:n])); out = rest[n:]
marks = [m["params"] for m in got if m.get("method") == "textDocument/publishDiagnostics"]
answers = {m["id"]: m for m in got if "id" in m}
fills = [i["textEdit"]["newText"] for i in answers[2]["result"]]
checks = [
  ("replies in order", [m["id"] for m in got if "id" in m] == [1, 2, 4, 3]),
  ("only the program is marked", all(m["uri"] == uri for m in marks)),
  ("the hole reported at its place", marks[0]["diagnostics"][0]["message"].startswith("1 hole to fill") and marks[0]["diagnostics"][0]["range"]["start"] == {"line": line, "character": col - 1}),
  ("completion offers the chain", "bind (map showNat fetch) save" in fills),
  ("a code action for the same fill", any(a["title"] == "Fill with bind (map showNat fetch) save" and a["edit"]["documentChanges"][0]["textDocument"]["version"] == 1 for a in answers[4]["result"])),
  ("filled, the program checks clean", marks[1]["version"] == 2 and marks[1]["diagnostics"] == []),
  ("a type mistake at its place", marks[2]["diagnostics"][0]["message"] == "argument: expected Text, found Nat"),
  ("shutdown answered, exit ends it", answers[3]["result"] is None and p.returncode == 0),
]
for name, ok in checks: print(("ok    " if ok else "WRONG ") + name)
sys.exit(0 if all(ok for _, ok in checks) else 1)
