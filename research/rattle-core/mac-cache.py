"""Print prebuilt inputs as JSON, or build an application with --app.

Example with local dependencies in topological order (each directory
contains lib.rt and all its sources, without symlinks or generated inputs):
  python3 mac-cache.py KIT --dep base=src/base --dep rules=src/rules,base \
      --app main.rt,rules -o app
Set ZEN_SCRATCH to a private persistent directory outside the source trees.
"""
import argparse
import re
import hashlib
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('kit', type=Path)
parser.add_argument('-O3', action='store_true')
parser.add_argument('--dep', action='append', default=[], metavar='NAME=DIR[,DEP...]')
parser.add_argument('--app', metavar='MAIN.rt[,DEP...]')
parser.add_argument('-o', default='app')
options = parser.parse_args()
kit = options.kit.resolve()
flags = ['-O3'] if options.O3 else []
root = Path(os.environ['ZEN_SCRATCH']).resolve()/'rattle-mac'
root.mkdir(mode=0o700, exist_ok=True)
libs = 'core os access global alloc heap std'.split()
args = ['--library-crates', ','.join(libs)]
digest = hashlib.sha256()
for path in (Path(__file__), kit/'rattle'):
    digest.update(hashlib.sha256(path.read_bytes()).digest())
digest.update(json.dumps(flags).encode())
crates = {name: (kit/'library'/name/'src', libs[:i]) for i,name in enumerate(libs)}
for spec in options.dep:
    name, sep, value = spec.partition('=')
    folder, *deps = value.split(',')
    if not sep or not folder or not re.fullmatch(r'[a-zA-Z_][a-zA-Z_0-9]*', name) or name in crates:
        parser.error(f'invalid or duplicate crate: {spec}')
    src = Path(folder).resolve()
    if src == root or src in root.parents:
        parser.error('keep ZEN_SCRATCH outside dependency sources')
    if any(dep not in crates or dep in libs for dep in deps):
        parser.error(f'list project dependencies before {name}, standard libraries are implicit')
    crates[name] = (src, libs + deps)

bases, inputs, closure = {}, [], {}
for name, (src, deps) in crates.items():
    if not (src/'lib.rt').is_file():
        parser.error(f'missing {src}/lib.rt')
    closure[name] = set(deps).union(*(closure[d] for d in deps))
    below = [bases[d] for d in bases if d in closure[name]]
    interfaces = [arg for base in below for arg in ('--interface',base+'.rti')]
    layouts = [arg for base in below for arg in ('--codegen-interface',base+'.rtc')]
    exports = [base+'.rtg' for base in below]
    key = digest.copy()
    key.update(json.dumps([name, deps, [Path(b).parent.name for b in below]]).encode())
    for path in sorted(src.rglob('*')):
        if path.is_symlink() and name not in libs:
            parser.error(f"symlink in dependency sources: {path}")
        if path.is_file():
            key.update(os.fsencode(path.relative_to(src)) + b'\0')
            key.update(hashlib.sha256(path.read_bytes()).digest())
    dest = root/(name+'-'+key.hexdigest())
    if not dest.exists():
        with tempfile.TemporaryDirectory(dir=root) as tmp:
            stage = Path(tmp)/'build'
            stage.mkdir()
            def run(step, ext, *inputs):
                sp.check_call([kit/'rattle',step,*args,'--crate-name',name,'--output',
                               name+ext,*inputs],cwd=stage,stdout=sys.stderr)
            run('interface','.rti','--codegen-output',name+'.rtc',*interfaces,*layouts,src/'lib.rt')
            run('bodies','.rtb','--export-output',name+'.rtg',*interfaces,*layouts,src/'lib.rt')
            run('object','.rts',*flags,name+'.rtb',*exports)
            try:
                stage.rename(dest)
            except OSError:
                if not dest.is_dir():
                    raise
    base = str(dest/name)
    bases[name] = base
    inputs.append(name+'='+base+'.rti'+''.join(','+dep for dep in deps))
if options.app:
    main, *deps = options.app.split(',')
    if 'app' in crates or any(d not in bases or d in libs for d in deps):
        parser.error('reserve app for the executable and name only declared project crates')
    sp.check_call([kit/'rattle','build','--unproved',*flags,'--target','aarch64-macos',
                   '--crate-name','app','--output',options.o,*args,*inputs,
                   ','.join(['app='+main,'core','std',*deps])])
else:
    print(json.dumps(inputs))
