"""Check refusals and harmless uses through native Gaucho."""
import json
from pathlib import Path
from subprocess import run
from tempfile import TemporaryDirectory

here = Path(__file__).resolve().parent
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
    r'print "extern \"C\" in a text is just text"',
    'let pointers = 3',
    'let unsafely = 1',
    'print 1 -- unsafe in a comment is fine',
]

driver = here.parents[1] / 'gaucho'
through = 0
with TemporaryDirectory() as tmp:
    src = Path(tmp) / 'case.gh'
    for line in [*reject, *accept]:
        src.write_text('main : Unit ->{Console} Unit\n' + line + '\nprint 1\n')
        p = run([driver, 'check', src], capture_output=True, text=True)
        if line in reject:
            if p.returncode != 1 or p.stdout or reject[line] not in p.stderr or f'{src}:2:' not in p.stderr:
                raise SystemExit(f'{line}: driver gave {p}')
            through += 1
        elif p.returncode or p.stdout != 'ok\n':
            raise SystemExit(f'{line}: wrongly refused: {p}')
print(json.dumps(dict(rejections=len(reject), acceptances=len(accept), throughDriver=through,
                      unsafeRejected=through == len(reject))))
