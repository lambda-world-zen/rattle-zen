"""python3 -I lang/compiler/noenv/check.py on an Apple silicon Mac."""
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

here = Path(__file__).resolve().parent
rz = here.parents[1] / 'gaucho'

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
        p = subprocess.run([rz, 'build', bad, '-o', root/'bad'], capture_output=True)
        require(p.returncode==1 and not (root/'bad').exists(), expr)
        require(b'no ambient environment' in p.stderr, expr)
    src = here/'settings.rz'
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
                   env=dict(PATH='/usr/bin:/bin', TMPDIR=tmp, HOME=tmp))
    os.environ['RZ_SYNTHETIC_MARKER']='synthetic'
    require(subprocess.call([witness])==7, 'positive control did not see marker')
    require(subprocess.call([witness], env={})==0, 'child inherited environment')
    require(subprocess.check_output([app],env={})==b'42\ngetenv is text\n','typed settings')
    require(subprocess.check_output([rz,'run',src])==b'42\ngetenv is text\n','driver output')
    # Substitute only the build output in a disposable kit. The real driver
    # still runs its check and launches the witness with its usual settings.
    home = Path(os.getenv('GAUCHO_HOME') or os.getenv('RZ_HOME') or
                Path.home()/'Library/Caches/rattle-zen/mac-v2').resolve()
    kits = list(home.glob('gaucho-*/gaucho'))
    require(kits, 'no native kit')
    for installed in kits:
        fake = root/installed.parent.name
        fake.mkdir()
        (fake/'rattle-aarch64-macos').symlink_to(installed.parent/'rattle-aarch64-macos')
        shim = fake/'gaucho'
        shim.write_text("""#!/bin/bash
set -eu
test -z "${RZ_SYNTHETIC_MARKER+x}"
test "$3" = -o
/bin/cp "$(dirname "$0")/../witness" "$4"
""")
        shim.chmod(0o700)
    require(subprocess.check_output([rz,'run',src], env=dict(os.environ,GAUCHO_HOME=tmp)) == b'',
            'witness did not run')
    print(json.dumps(dict(refused=len(cases),driverIntegrated=True,driversProbed=1,
                          emptyChild=True,controlDetected=True,typedSettings=True)))
