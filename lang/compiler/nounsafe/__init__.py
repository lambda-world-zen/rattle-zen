"""No unsafe in Rattle Zen: no program can opt out of the language's rules.

The surface has no unsafe blocks, raw pointers, zero-filled or uninitialised storage, or foreign code, and
this module refuses every spelling of them with a message that says what to write instead. Words inside
text literals and comments are not code and are left alone. A second check runs on the Rattle the driver
generates: if any unsafe reached it, that is a compiler bug, and the build stops before the back end.

What the runtime and the standard library need below the surface (memory, threads, the fiber scheduler)
lives in the compiler's trusted core, which programs cannot name. lang/runtime/fiber is written without
unsafe and its build refuses any.
"""
import re

TEXT = re.compile(r'"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\])*\'')
RULES = [
    (r'\bunsafe\b', 'unsafe is not part of Rattle Zen: no code can opt out of the language rules'),
    (r'\*\s*(?:const|mut)\b|&\s*raw\b|\bnull_mut\b|\bptr\b|\bpointer\b|\bas_ptr\b|\baddr_of\b',
     'raw pointers are not part of Rattle Zen: pass the value itself, or an Option or Result for absence'),
    (r'\bzeroed\b|\buninit\w*\b|\bMaybeUninit\b|\bassume_init\w*\b|\btransmute\w*\b',
     'zero-filled or uninitialised storage is not part of Rattle Zen: give every value when it is made'),
    (r'\bextern\b|\bno_mangle\b|\bffi\b|\blink_name\b|#\s*!?\s*\[',
     'foreign code and compiler attributes are not part of Rattle Zen: there is no C interface'),
    (r'\basm\b|\bglobal_asm\b', 'inline assembly is not part of Rattle Zen'),
]
RULES = [(re.compile(p), m) for p, m in RULES]


def code_of(line):
    """The line without its text literals and its -- comment."""
    line = TEXT.sub('""', line)
    return line.split('--', 1)[0]


def refuse(line, fail):
    """Stops with the first rule the line breaks; returns quietly when it breaks none."""
    code = code_of(line)
    for pattern, message in RULES:
        if pattern.search(code):
            fail(message)


def emitted(rattle):
    """The generated Rattle must hold no unsafe; finding one is a driver bug, never the user's."""
    body = TEXT.sub('""', rattle)
    if re.search(r'\bunsafe\b|\*\s*(?:const|mut)\b|\bzeroed\b|\bMaybeUninit\b|\btransmute\b|\bextern\b', body):
        raise SystemExit('internal error: the driver generated unsafe Rattle; nothing was built')
