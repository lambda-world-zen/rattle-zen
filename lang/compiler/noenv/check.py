"""python3 -I lang/compiler/noenv/check.py on an Apple silicon Mac."""
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent))
sys.dont_write_bytecode = True
import noenv
rz = here.parents[1] / 'rz'

cases = ['getenv("X")', 'setenv("X", "Y")', 'unsetenv("X")', 'putenv("X=Y")',
         'std::env::var_os("X")', 'std :: env :: vars()', 'process.env.X',
         'os.environ', 'System.getenv("X")', 'environment', 'env!("X")',
         'option_env!("X")', 'Env.get "X"', 'dotenv()', 'getEnv "X"', 'set_var "X"']
def require(value, why):
    if not value:
        raise SystemExit(why)

with TemporaryDirectory() as tmp:
    root = Path(tmp)
    bad = root / 'bad.rz'
    for expr in cases:
        src = 'main : Unit ->{Console} Unit\nprint '+expr+'\n'
        bad.write_text(src)
        try:
            noenv.check(bad, src)
        except SystemExit as exc:
            require('no ambient environment' in str(exc), expr)
        else:
            raise SystemExit('accepted '+expr)
        p = subprocess.run([rz, 'build', bad, '-o', root/'bad'], capture_output=True)
        require(p.returncode==1 and not (root/'bad').exists(), expr)
        require(b'no ambient environment' in p.stderr, expr)
    for code in ['std::env::vars()', 'option_env!("X")', 'std::process::Command::new("x")']:
        try:
            noenv.emitted(code)
        except SystemExit:
            continue
        raise SystemExit('generated operation accepted')
    src = here/'settings.rz'
    noenv.check(src, src.read_text())
    noenv.emitted(subprocess.check_output([rz, 'emit', src], text=True))
    app = root/'settings'
    subprocess.run([rz, 'build', src, '-o', app], check=True)
    # Trusted host witness, never linked into a user program. Print no values.
    witness = root/'witness'
    code = b"""#include <stdlib.h>
int main(int argc, char **argv, char **envp) {
  if (getenv("RZ_SYNTHETIC_MARKER")) return 7;
  return argc == 1 && envp && !*envp ? 0 : 8;
}
"""
    subprocess.run(['/usr/bin/cc','-x','c','-','-o',witness], input=code, check=True,
                   env=noenv.tools(root))
    os.environ['RZ_SYNTHETIC_MARKER']='synthetic'
    require(subprocess.call([witness])==7, 'positive control did not see marker')
    require(noenv.launch(witness)==0, 'child inherited environment')
    require(subprocess.check_output([app],env={})==b'42\ngetenv is text\n','typed settings')
    require(subprocess.check_output([rz,'run',src])==b'42\ngetenv is text\n','driver output')
    # Host-only test kit returns the witness in place of the built executable.
    # This also detects an accidental direct subprocess.call in any driver.
    shim = root/'rattle-mac'
    shim.write_text("""#!/bin/bash
set -eu
test -z "${RZ_SYNTHETIC_MARKER+x}"
test "$3" = -o
/bin/cp "$(dirname "$0")/witness" "$4"
""")
    shim.chmod(0o700)
    for command in ([rz], [sys.executable,here.parent/'core/main.py'],
                    [sys.executable,here.parent/'hkt/rzc.py']):
        subprocess.run([*command,'run',src],check=True,env=dict(os.environ,RZ_HOME=tmp))
    print(json.dumps(dict(refused=len(cases),driverIntegrated=True,driversProbed=3,
                          emptyChild=True,controlDetected=True,typedSettings=True)))
