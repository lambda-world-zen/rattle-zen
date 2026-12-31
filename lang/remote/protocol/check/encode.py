# Independent encoder for the Gaucho Remote fixtures: written from the format
# described in ../src/lib.rs, sharing no code with it. Writes stream.bin.
import hashlib, struct, sys

def frame(kind, payload):
    body = b"GHRP" + bytes([2, 1, 1, kind]) + payload
    return struct.pack(">I", len(body)) + body

ID = bytes(range(16))
ROOT = hashlib.sha256(b"root").digest()
SIG = hashlib.sha256(b"sig").digest()
def text(s): b = s.encode(); return struct.pack(">I", len(b)) + b
NAT, TEXT, PAIR, OPT, LIST = 2, 3, 4, 5, 6

hello = frame(0, struct.pack(">I", 1 << 20))
# inc 40, no grants
call_nat = frame(1, ID + ROOT + SIG + struct.pack(">QB", 1000, 0) + bytes([NAT]) + struct.pack(">Q", 40))
# (40, ["a", "é"]) with one read grant
grant = bytes([1]) + hashlib.sha256(b"obj").digest() + struct.pack(">IQ", 4096, 10000)
call_pair = frame(1, ID + ROOT + SIG + struct.pack(">QB", 30000, 1) + grant
                  + bytes([PAIR, NAT, LIST, TEXT]) + struct.pack(">QI", 40, 2) + text("a") + text("é"))
reply_ok = frame(2, ID + bytes([0, OPT, NAT, 1]) + struct.pack(">Q", 42))
reply_err = frame(2, ID + bytes([1]) + struct.pack(">H", 7) + text("no such definition"))
reply_cancel = frame(2, ID + bytes([2]))
reply_unknown = frame(2, ID + bytes([3]))
objs = sorted([b"inc x = x + 1", b"dependency"], key=lambda b: hashlib.sha256(b).digest())
need = frame(3, ID + struct.pack(">H", 2) + b"".join(hashlib.sha256(o).digest() for o in objs))
objects = frame(4, ID + struct.pack(">H", 2)
                + b"".join(hashlib.sha256(o).digest() + struct.pack(">I", len(o)) + o for o in objs))
frames = [hello, call_nat, call_pair, reply_ok, reply_err, reply_cancel, reply_unknown, need, objects,
          frame(5, b""), frame(6, bytes([1]) + ID), frame(6, bytes([0])), frame(7, ID)]
open(sys.argv[1], "wb").write(b"".join(frames))
open(sys.argv[2], "w").write(" ".join(str(len(f)) for f in frames) + "\n")
