"""Host boundary shared by the Rattle Zen compilers. No ambient app settings."""
from pathlib import Path
import re
import subprocess

# Diagnostics only. Authority comes from the closed set of compiler primitives.
_LITERAL = re.compile(r'"(?:\\.|[^"\\])*"')
_FORBIDDEN = re.compile(
    r'\b(?:env|environ|environment|environb|get_?env|set_?env|unset_?env|put_?env|'
    r'clearenv|getEnvironmentVariable|getEnvironmentVariables|getEnvironment|'
    r'setEnvironmentVariable|option_env|set_var|remove_var|dotenv|processEnv)\b', re.I)
_MESSAGE = 'no ambient environment in Rattle Zen; pass typed settings or a scoped service explicitly'


def refuse(line, fail):
    code = _LITERAL.sub('""', line).split('--', 1)[0]
    if _FORBIDDEN.search(code):
        fail(_MESSAGE)


def check(path, source):
    for n, line in enumerate(source.splitlines(), 1):
        def fail(message):
            raise SystemExit(f'{path}:{n}: {message}')
        refuse(line, fail)
    return source


def emitted(code):
    # Do not treat "--" as a comment in generated Rust-dialect Rattle.
    body = _LITERAL.sub('""', code)
    if _FORBIDDEN.search(body) or re.search(r'\b(?:Command|include_bytes|include_str)\b', body):
        raise SystemExit('internal error: ambient host operation in generated Rattle')
    return code


def tools(work):
    """Build-only settings. The caller chooses the pinned kit before spawning."""
    root = str(Path(work).resolve(strict=True))
    return {'PATH': '/usr/bin:/bin:/usr/sbin:/sbin', 'HOME': root,
            'TMPDIR': root, 'LC_ALL': 'C'}


def launch(executable):
    # No shell, search path, extra arguments, inherited descriptors or stdin.
    return subprocess.call([str(Path(executable).resolve(strict=True))], env={},
                           close_fds=True, stdin=subprocess.DEVNULL)
