# Scripted editor for gaucho lsp over a real pipe.
#   python3 -I client.py SERVER DOC.gh LIBRARY...
# Prints one line per step, "all as expected" and exit 0 only when every step holds.
import json, os, select, subprocess, sys, time

server, doc, libs = sys.argv[1], sys.argv[2], sys.argv[3:]
text = open(doc, encoding="utf-8").read()
uri = "file:///work/" + os.path.basename(doc)
p = subprocess.Popen([server, *libs], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
fails = 0
buf = b""

def frame(o):
    b = json.dumps(o, ensure_ascii=False, separators=(",", ":")).encode()
    return b"Content-Length: %d\r\n\r\n" % len(b) + b

def write(*objs):
    p.stdin.write(b"".join(frame(o) for o in objs)); p.stdin.flush()

def read(timeout=300):
    global buf
    end = time.time() + timeout
    while True:
        if b"\r\n\r\n" in buf:
            head, rest = buf.split(b"\r\n\r\n", 1)
            n = int(head.split(b":")[1])
            if len(rest) >= n:
                buf = rest[n:]
                return json.loads(rest[:n].decode())
        left = end - time.time()
        if left <= 0 or not select.select([p.stdout], [], [], left)[0]:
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
        print("  got", json.dumps(got)[:600])

def req(i, m, params): return {"jsonrpc": "2.0", "id": i, "method": m, "params": params}
def note(m, params): return {"jsonrpc": "2.0", "method": m, "params": params}
td = {"uri": uri}
lines = text.split("\n")
hl = next(i for i, l in enumerate(lines) if "?h" in l)
hc = lines[hl].index("?h")
hole = {"line": hl, "character": hc}
whole = lambda v, t: note("textDocument/didChange", {"textDocument": {"uri": uri, "version": v}, "contentChanges": [{"text": t}]})
def diags(r): return r and r.get("method") == "textDocument/publishDiagnostics" and r["params"]

write(req(1, "initialize", {"capabilities": {}}))
r = read()
check("initialize offers completion and code actions", r and "codeActionProvider" in r["result"]["capabilities"] and "completionProvider" in r["result"]["capabilities"], r)

write(note("initialized", {}), note("textDocument/didOpen", {"textDocument": {"uri": uri, "languageId": "gaucho", "version": 1, "text": text}}))
d = diags(read())
ok = d and d["version"] == 1 and len(d["diagnostics"]) == 1 and d["diagnostics"][0]["range"]["start"] == hole and d["diagnostics"][0]["message"].startswith("1 hole to fill")
check("open: the hole reported at its place", ok, d)

write(req(2, "textDocument/codeAction", {"textDocument": td, "range": {"start": hole, "end": hole}, "context": {"diagnostics": []}}))
r = read()
acts = (r or {}).get("result") or []
want = "Fill ?h with bind (map showNat fetch) save"
act = next((a for a in acts if a["title"] == want), None)
check(f"code action at the hole: {want}", act is not None and act["command"]["command"] == "gaucho.fill" and act["command"]["arguments"][1] == 1 and "edit" not in act, r)
for a in acts:
    print("   ", a["title"])

def apply(t, e):
    s, f = e["range"]["start"], e["range"]["end"]
    ls = t.split("\n")
    ls[s["line"]] = ls[s["line"]][:s["character"]] + e["newText"] + ls[f["line"]][f["character"]:]
    return "\n".join(ls)

write(req(20, "workspace/executeCommand", act["command"] if act else {}))
a1, a2 = read(), read()
ae = next((x for x in (a1, a2) if x and x.get("method") == "workspace/applyEdit"), None)
done = next((x for x in (a1, a2) if x and x.get("id") == 20), None)
dc = ae and ae["params"]["edit"]["documentChanges"][0]
check("chosen: the server sends the editor a versioned edit for version 1", dc and dc["textDocument"]["version"] == 1 and done and done.get("result") is None, [a1, a2])
filled = apply(text, dc["edits"][0]) if dc else None
write({"jsonrpc": "2.0", "id": ae["id"] if ae else 0, "result": {"applied": True}}, whole(2, filled or text))
d = diags(read())
check("filled program checks clean (no diagnostics)", filled and d and d["version"] == 2 and d["diagnostics"] == [], d)
print("    " + (filled or "").split("\n")[hl])

write(whole(3, text))
d = diags(read())
check("hole back: reported again", d and d["version"] == 3 and len(d["diagnostics"]) == 1, d)
write(req(21, "workspace/executeCommand", act["command"] if act else {}))
r = read()
check("the fill offered for version 1, chosen at version 3, is refused and nothing is sent", r and r.get("id") == 21 and r.get("error", {}).get("code") == -32801, r)
if r and "error" in r:
    print("    " + r["error"]["message"])

write(req(3, "textDocument/codeAction", {"textDocument": td, "range": {"start": hole, "end": hole}}), whole(4, text + "\n-- edited \u00e9\U0001F600\n"))
r1, r2 = read(), read()
got = [x for x in (r1, r2) if x and x.get("id") == 3]
check("fill asked, then the file edited: answered as changed", got and got[0].get("error", {}).get("code") == -32801, [r1, r2])

write(req(4, "textDocument/completion", {"textDocument": td, "position": hole}), note("$/cancelRequest", {"id": 4}))
r = read()
check("fill asked, then cancelled: answered once as cancelled", r and r.get("id") == 4 and r.get("error", {}).get("code") == -32800, r)

write(req(5, "textDocument/completion", {"textDocument": td, "position": hole}))
r = read()
labels = [i["label"] for i in (r or {}).get("result") or []]
check("completion at the hole lists bind (map showNat fetch) save", "bind (map showNat fetch) save" in labels, r)

bad = text.replace("?h", "fetch")
write(whole(6, bad))
d = diags(read())
check("a type mistake shown at its place", d and d["version"] == 6 and len(d["diagnostics"]) == 1 and d["diagnostics"][0]["range"]["start"] == hole, d)
if d and d["diagnostics"]:
    print("    " + d["diagnostics"][0]["message"])

write(req(6, "textDocument/completion", {"textDocument": td, "position": {"line": 0, "character": 3}}))
r = read()
check("no hole under the cursor: nothing offered", r and r.get("result") == [], r)

write(req(7, "shutdown", None)); r = read()
check("shutdown", r and r.get("id") == 7 and r.get("result") is None, r)
write(note("exit", None))
try:
    code = p.wait(60)
except subprocess.TimeoutExpired:
    p.kill(); code = None
err = p.stderr.read().decode()
check("exit 0 after shutdown", code == 0, code)
dropped = err.count("dropped a late search result")
check(f"late results of the edited and cancelled requests dropped ({dropped})", dropped == 2, err[-400:])
print("all as expected" if not fails else f"{fails} differ")
sys.exit(1 if fails else 0)
