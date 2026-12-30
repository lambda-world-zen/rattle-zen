"""Rejection and acceptance programs for no unsafe. Runs the rules directly, then, when the driver calls them,
through ./lang/rz emit so every refusal names the file and line. Prints the score's evidence as JSON."""
import json
import sys
from pathlib import Path
from subprocess import run
from tempfile import TemporaryDirectory

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent))
sys.dont_write_bytecode = True
import nounsafe

reject = {
    'unsafe { print 1 }': 'unsafe is not part',
    'let x = unsafe(1)': 'unsafe is not part',
    'let p = *const 0': 'raw pointers',
    'let p = *mut x': 'raw pointers',
    'let p = ptr.null()': 'raw pointers',
    'let p = null_mut()': 'raw pointers',
    'let p = &raw x': 'raw pointers',
    'let a = x.as_ptr()': 'raw pointers',
    'let z = zeroed()': 'zero-filled',
    'let z = MaybeUninit.uninit()': 'zero-filled',
    'let z = z.assume_init()': 'zero-filled',
    'let t = transmute(0)': 'zero-filled',
    'extern "C" fn puts()': 'foreign code',
    'let f = ffi.puts': 'foreign code',
    '#[no_mangle]': 'foreign code',
    '#![allow(unsafe_code)]': 'compiler attributes',
    'let a = asm("nop")': 'inline assembly',
}
accept = [
    'print "unsafe, raw pointers and zeroed memory are only words here"',
    "print 'extern \"C\" in a text is just text'",
    'let pointers = 3',
    'let unsafely = 1',
    'print 1 -- unsafe in a comment is fine',
]

class Refused(Exception):
    pass

def fail(message):
    raise Refused(message)

for line, why in reject.items():
    try:
        nounsafe.refuse(line, fail)
    except Refused as e:
        if why not in str(e):
            raise SystemExit(f'{line}: refused for the wrong reason: {e}')
        continue
    raise SystemExit(f'{line}: was accepted')
for line in accept:
    try:
        nounsafe.refuse(line, fail)
    except Refused as e:
        raise SystemExit(f'{line}: wrongly refused: {e}')
for bad in ['fn main() { unsafe { } }', 'let p: *const u8;', 'std::mem::zeroed()']:
    try:
        nounsafe.emitted(bad)
    except SystemExit:
        continue
    raise SystemExit(f'generated {bad!r} passed the back-end guard')
nounsafe.emitted('fn main() { println!("{}", "unsafe"); }')

# Through the driver, once it calls the rules: each refusal must start with file:line.
rz = here.parents[1] / 'rz'
through = 0
if 'nounsafe' in rz.read_text():
    with TemporaryDirectory() as tmp:
        src = Path(tmp) / 'bad.rz'
        for line, why in reject.items():
            src.write_text('main : Unit ->{Console} Unit\n' + line + '\n')
            p = run([sys.executable, rz, 'emit', src], capture_output=True, text=True)
            if p.returncode != 1 or p.stdout or why not in p.stderr or not p.stderr.startswith(f'{src}:2:'):
                raise SystemExit(f'{line}: driver gave {p}')
            through += 1
print(json.dumps(dict(rejections=len(reject), acceptances=len(accept), throughDriver=through,
                      unsafeRejected=through == len(reject))))
