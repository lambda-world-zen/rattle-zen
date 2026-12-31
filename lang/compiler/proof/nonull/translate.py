"""Ties the no-null proof to what the compiler really emits: each program's core, after the last pass, in the model.

    sudo -n python3 lang/compiler/proof/nonull/translate.py [--keep DIR] [--emit] [program.rz ...]

For each program (the core examples, the type-class examples and hello by default) it compiles to the typed core
with Gaucho’s native checker, linker and applicable fusion rewrites, translates the core into the terms and declarations of specs/Lib.antt
(data types numbered, variables as positions, every match with one entry per constructor in order), and writes a
proof module that gives the typing derivation of every definition. Rattle's prover then has to accept
`program-ok : ProgOk decls sigs prog` and `main-never-null`, which says by the proved theorem never-null that main,
evaluated for any amount of fuel, is never null. A program the compiler accepts but the model cannot express, or
whose derivation the prover refuses, fails the check.

programs/refused/*.py are cores no pass may produce, each with the refusal it must get: from the translator, or
from the prover at the named definition. --emit prints the translation of the first program and stops.
The kit, the prover's source and its base work folder are check.sh's.
"""
import dataclasses, importlib.util, json, os, subprocess, sys, tempfile
from pathlib import Path

here = Path(__file__).resolve().parent
lang = here.parents[2]
repo = lang.parent
sys.path.insert(0, str(here))
sys.setrecursionlimit(20000)
import native as ir  # noqa: E402

KIT = Path('/mnt/data/zen-rattle/x86/rattle-x86_64-linux')
SOURCE = Path(os.environ.get('RATTLE_PROVE', '/mnt/data/zen-rattle/prove'))
BASE = SOURCE / 'work'
OPS = {name: name for name in ir.PRIMS}


class Outside(Exception):
    """The core holds something the model has no form for."""


# ---------------------------------------------------------------- types and declarations

class Translate:
    def __init__(self, m):
        self.m = m
        self.datas = {}         # the applied data type, as text -> (index, its type)
        self.decls = []         # per index: [(constructor, [field type])]
        self.texts = {}
        self.names = list(m.globals)

    def ty(self, t):
        """A core type as a model type, numbering each applied data type the first time it is seen."""
        f = ir.parts(t)
        if f:
            return f'(tfn {self.ty(f[0])} {self.ty(f[1])})'
        if t == ir.NAT:
            return 'tnat'
        if t == ir.TEXT:
            return 'ttext'
        if t == ir.BOOL:
            return 'tbool'
        if t == ir.UNIT:
            return 'tunit'
        return f'(tdat {self.data(t)})'

    def data(self, t):
        head, args = ir.spine(t)
        name = head
        if name not in self.m.datas:
            raise Outside(f'the type {repr(t)} is not a data type after specialisation')
        key = repr(t)
        if key not in self.datas:
            self.datas[key] = (len(self.decls), t)
            self.decls.append(None)
            d = self.m.datas[name]
            env = dict(zip(d.params, args))
            self.decls[self.datas[key][0]] = [(c, [self.ty(ir.put(f, env)) for f in fs]) for c, fs in d.ctors.items()]
        return self.datas[key][0]

    def ctors(self, t):
        return self.decls[self.data(t)]

    # ---------------------------------------------------------------- the type of a core term

    def type_of(self, e):
        if isinstance(e, ir.Local):
            return e.type
        if isinstance(e, ir.Global):
            return self.m.globals[e.name][0]
        if isinstance(e, ir.Lit):
            return {int: ir.NAT, str: ir.TEXT, tuple: ir.UNIT}[type(e.value)]
        if isinstance(e, ir.Lam):
            return ir.fun(e.var.type, self.type_of(e.body), e.uses)
        if isinstance(e, ir.Call):
            return ir.parts(self.type_of(e.head))[1]
        if isinstance(e, ir.Let):
            return self.type_of(e.body)
        if isinstance(e, ir.Make):
            name, _ = self.m.owner(e.ctor)
            return ir.applied(name, e.types)
        if isinstance(e, ir.Case):
            return self.type_of(e.arms[0][2] if e.arms else e.default[1])
        if isinstance(e, ir.Prim):
            return ir.PRIMS[e.name]
        raise Outside(f'{type(e).__name__} is left after the last pass')

    # ---------------------------------------------------------------- terms, with the derivation of their type

    def term(self, e, scope):
        """(model term, derivation of `Has decls sigs Γ term t`) where Γ is the types of scope, nearest first."""
        if isinstance(e, ir.Local):
            if e not in scope:
                raise Outside(f'{e.name} is used outside its scope')
            return f'(var {scope.index(e)})', 'refl'
        if isinstance(e, ir.Global):
            return f'(glob {self.names.index(e.name)})', 'refl'
        if isinstance(e, ir.Lit):
            v = e.value
            if isinstance(v, bool) or not isinstance(v, (int, str, tuple)):
                raise Outside(f'{v!r} is not a value of the model')
            if isinstance(v, int):
                if not 0 <= v < 2 ** 64:
                    raise Outside(f'{v} is not a Nat')
                return f'(lit {v})', 'refl'
            if isinstance(v, str):
                return f'(text {self.texts.setdefault(v, len(self.texts))})', 'refl'
            if v != ():
                raise Outside(f'{v!r} is not a value of the model')
            return 'unit', 'refl'
        if isinstance(e, ir.Lam):
            body, hb = self.term(e.body, [e.var] + scope)
            return f'(lam {self.ty(e.var.type)} {body})', f'({self.ty(self.type_of(e.body))}, refl, {hb})'
        if isinstance(e, ir.Call):
            f, hf = self.term(e.head, scope)
            x, hx = self.term(e.argument, scope)
            return f'(app {f} {x})', f'({self.ty(self.type_of(e.argument))}, {hf}, {hx})'
        if isinstance(e, ir.Let):
            x, hx = self.term(e.value, scope)
            b, hb = self.term(e.body, [e.var] + scope)
            return f'(tlet {x} {b})', f'({self.ty(e.var.type)}, {hx}, {hb})'
        if isinstance(e, ir.Make):
            name, d = self.m.owner(e.ctor)
            if name == 'Bool':
                return ('yes' if e.ctor == 'True' else 'no'), 'refl'
            t = self.type_of(e)
            cs = self.ctors(t)
            c = [k for k, _ in cs].index(e.ctor)
            fs, hs = self.all(e.fields, scope, cs[c][1])
            return f'(make {self.data(t)} {c} {fs})', f'(refl, {decl(cs)}, refl, {tys(cs[c][1])}, refl, {hs})'
        if isinstance(e, ir.Case):
            return self.case(e, scope)
        if isinstance(e, ir.Prim):
            if e.name not in OPS:
                raise Outside(f'the operation {e.name} is not in the model')
            xs, hs = self.all(e.args, scope, None)
            return f'(prim {OPS[e.name]} {xs})', f'(refl, {hs})'
        raise Outside(f'{type(e).__name__} is left after the last pass')

    def all(self, es, scope, want):
        """Tms and the HasAll derivation, built from the end: (h, rest), and tt for the empty list."""
        terms, hs = 'tnil', 'tt'
        for e in reversed(es):
            x, h = self.term(e, scope)
            terms, hs = f'(tcons {x} {terms})', f'({h}, {hs})'
        return terms, hs

    def case(self, e, scope):
        t = self.type_of(e.value)
        s, hs = self.term(e.value, scope)
        if t == ir.BOOL:
            return self.test(e, s, hs, scope)
        cs = self.ctors(t)
        given = {c: (vs, b) for c, vs, b in e.arms}
        unknown = set(given) - {c for c, _ in cs}
        if unknown:
            raise Outside(f'constructors {", ".join(sorted(unknown))} do not belong to {repr(t)}')
        result = self.ty(self.type_of(e))
        if e.default:
            arms, ok = self.term(e.default[1], [e.default[0]] + scope)
            arms, ok = f'(adflt {arms})', ok
        else:
            arms, ok = 'anil', 'tt'
        for c, _ in reversed(cs):
            if c in given:
                vs, b = given[c]
                body, hb = self.term(b, list(vs) + scope)
                arms, ok = f'(arm {body} {arms})', f'({hb}, {ok})'
            else:
                arms, ok = f'(skip {arms})', f'(refl, {ok})'
        return f'(tcase {s} {arms})', f'({self.data(t)}, {hs}, {decl(cs)}, refl, {ok})'

    def test(self, e, s, hs, scope):
        """A match on Bool is the model's `tif`. With a default, which sees the whole value, the value is bound first."""
        given = {c: b for c, _, b in e.arms}
        if set(given) - {'True', 'False'}:
            raise Outside('a match on Bool with a constructor that is not True or False')
        if not e.default:
            (a, ha), (b, hb) = self.term(given['True'], scope), self.term(given['False'], scope)
            return f'(tif {s} {a} {b})', f'({hs}, {ha}, {hb})'
        inner = [e.default[0]] + scope
        side = {c: self.term(given[c], inner) if c in given else self.term(e.default[1], inner) for c in ('True', 'False')}
        (a, ha), (b, hb) = side['True'], side['False']
        return f'(tlet {s} (tif (var 0) {a} {b}))', f'(tbool, {hs}, (refl, {ha}, {hb}))'

    # ---------------------------------------------------------------- the module

    def module(self):
        sigs = [self.ty(t) for t, _ in self.m.globals.values()]
        bodies = [self.term(body, []) for _, body in self.m.globals.values()]
        if 'main' not in self.names:
            raise Outside('no main')
        mi = self.names.index('main')
        lines = [HEADER]
        lines.append('-- Data types, numbered as `tdat` counts them:')
        lines += [f'--   {i} {key}' for key, (i, _) in sorted(self.datas.items(), key=lambda kv: kv[1][0])]
        lines.append('abbrev pub decls : Decls')
        lines.append('decls = ' + lst([decl(cs) for cs in self.decls]))
        lines.append('')
        lines.append('-- Definitions, numbered as `glob` counts them: ' + ', '.join(f'{i} {n}' for i, n in enumerate(self.names)))
        lines.append('abbrev pub sigs : List Ty')
        lines.append('sigs = ' + lst(sigs))
        lines.append('')
        for i, (n, (term, _)) in enumerate(zip(self.names, bodies)):
            lines.append(f'-- {n}')
            lines.append(f'abbrev pub g{i} : Tm')
            lines.append(f'g{i} = {term}')
            lines.append('')
        lines.append('abbrev pub prog : Tms')
        lines.append('prog = ' + ''.join(f'tcons g{i} (' for i in range(len(bodies))) + 'tnil' + ')' * len(bodies))
        lines.append('')
        if self.texts:
            lines.append('-- Text literals, numbered as `text` counts them: ' + json.dumps(list(self.texts), ensure_ascii=False))
        for i, (n, (_, h)) in enumerate(zip(self.names, bodies)):
            lines.append(f'has{i} : Has decls sigs [] g{i} {sigs[i]}')
            lines.append(f'has{i} = {h}')
            lines.append('')
        chain = 'tt'
        for i in reversed(range(len(bodies))):
            chain = f'(has{i}, {chain})'
        lines.append('pub program-ok : ProgOk decls sigs prog')
        lines.append(f'program-ok = all-ok prog sigs {chain}')
        lines.append('')
        lines.append('-- Running the compiled main, with any amount of fuel, never gives null.')
        run = f'(app (glob {mi}) unit)'
        lines.append(f'pub main-never-null : (n : ℕ) → eval n prog vnil {run} ≡ Some vnull → ⊥')
        lines.append(f'main-never-null n q = never-null n prog program-ok vnil [] {run} tunit tt (tunit, refl, refl) q')
        return '\n'.join(lines) + '\n'


def lst(items):
    return ' ∷ '.join(items + ['[]']) if items else '[]'


def tys(ts):
    return f'({lst(ts)})'


def decl(cs):
    return '(' + lst([tys(fs) for _, fs in cs]) + ')'


HEADER = '''-- Generated by lang/compiler/proof/nonull/translate.py from the compiler's core after its last pass. Do not edit.
from RattleGenerated.Prelude use ⊤, ℕ, Bool, true, false, List, [], ◌∷◌, ◌≡◌, Option, None, Some, refl
from Prim.Native.Nat use suc, zero
from std.Path use subst, ap
from Rattle.nonull_core.specs use
    Ty, tnat, ttext, tbool, tunit, tfn, tdat, Decls, Op,
    addNat, subNat, mulNat, ltNat, joinText, showNat, eqNat, eqText, eqBool, eqUnit, printNat, printText, printBool,
    Tm, var, glob, lit, text, unit, yes, no, lam, app, tlet, make, tcase, tif, prim, Tms, tnil, tcons,
    Arms, anil, adflt, arm, skip, nth, tnth, Has, HasAll, ArmsOk, V, vnull, Vs, vnil, eval, ProgOk
from Rattle.nonull_core.crate.proofs.Preservation use never-null, none≢some, some-inj

-- Every definition typed, one after the other: what ProgOk asks for, given as a list.
abbrev AllOk : Decls → List Ty → Tms → List Ty → Type 0
AllOk D S tnil [] = ⊤
AllOk D S (tcons b P) (t ∷ T) = Has D S [] b t × AllOk D S P T
AllOk D S _ _ = ⊥

all-ok : {D : Decls} {S : List Ty} (P : Tms) (T : List Ty) → AllOk D S P T → (g : ℕ) (b : Tm) (t : Ty)
  → tnth P g ≡ Some b → nth T g ≡ Some t → Has D S [] b t
all-ok tnil T a g b t p q = absurd (none≢some p)
all-ok (tcons e P) [] a g b t p q = absurd a
all-ok {D = D} {S = S} (tcons e P) (u ∷ T) a zero b t p q =
    subst (λ z. Has D S [] z t) (some-inj p) (subst (λ s. Has D S [] e s) (some-inj q) a.0)
all-ok (tcons e P) (u ∷ T) a (suc g) b t p q = all-ok P T a.1 g b t p q
'''


# ---------------------------------------------------------------- the prover

PROVE = r'''
set -uo pipefail
kit=$1 source=$2 base=$3 crate=$4 out=$5 repo=$6
export LC_ALL=C
eval "$(sed -n '/^libraries=(/,/)$/p' "$repo/core-rattle/prove.sh")"
logic=()
for it in "${libraries[@]}"; do
  folder=${it#*=}; [[ $folder = antt/* ]] || folder=rattle/logic/$folder
  logic+=(--logic "${it%%=*}=$source/$folder/src")
done
"$kit/rattle" interface --crate-name nonull_core --interface "$base/core.rti" --codegen-interface "$base/core.rtc" \
  --output "$out.rti" --codegen-output "$out.rtc" "$crate/src/lib.rt" || exit 1
files=()
while read -r f; do files+=(--spec "${f#specs/}=$crate/$f"); done < <(cd "$crate" && find specs -name '*.antt' | sort)
while read -r f; do files+=(--antt "${f#proofs/}=$crate/$f"); done < <(cd "$crate" && find proofs -name '*.antt' | sort)
"$kit/rattle" theorem --crate-name nonull_core --threads 2 --logic-hashes "$base/hashes" "${logic[@]}" \
  --checked-logic "$base/logic" --contracts "$base/core.contracts" --untracked --interface "$base/core.rti" \
  "${files[@]}" --output "$out.theorem" "$crate/src/lib.rt"
'''


def prove(antt, work, name):
    """Puts the module beside the proofs in a copy of the crate and runs the prover. (accepted, log)."""
    crate = work / name
    crate.mkdir(parents=True)
    for part in ('src', 'specs', 'proofs'):
        subprocess.run(['cp', '-R', here / part, crate], check=True)
    (crate / 'proofs/Program.antt').write_text(antt, encoding='utf8')
    lib = crate / 'proofs/Lib.antt'
    lib.write_text(lib.read_text('utf8').rstrip('\n') + '\npub mod Program\n', encoding='utf8')
    out = work / f'{name}.out'
    run = subprocess.run(['bash', '-c', PROVE, 'prove', str(KIT), str(SOURCE), str(BASE), str(crate), str(out), str(repo)],
                         capture_output=True, text=True)
    log = run.stdout + run.stderr
    (work / f'{name}.log').write_text(log, encoding='utf8')
    return run.returncode == 0 and Path(f'{out}.theorem').exists() and Path(f'{out}.theorem').stat().st_size > 0, log


def main_():
    args = sys.argv[1:]
    keep = None
    if '--keep' in args:
        at = args.index('--keep')
        keep = Path(args[at + 1])
        del args[at:at + 2]
    emit = '--emit' in args
    paths = [Path(a).resolve() for a in args if a != '--emit'] or ir.programs()
    tmp = tempfile.TemporaryDirectory()
    exe = Path(tmp.name) / 'export'
    subprocess.run([here / 'export.sh', exe], check=True)
    if emit:
        print(Translate(ir.compile_(exe, paths[0])).module(), end='')
        return 0
    for it in (KIT / 'rattle', BASE / 'logic.done', BASE / 'core.done', BASE / 'hashes'):
        if not it.exists():
            print(f'missing: {it} (core-rattle/prove.sh KIT SOURCE BASE logic, then core)')
            return 2
    work = Path(tempfile.mkdtemp(prefix='nonull-programs.', dir=keep))
    print(f'compiler {subprocess.run(["sha256sum", KIT / "rattle"], capture_output=True, text=True).stdout[:16]}, work in {work}')
    bad, rows = 0, []
    for p in paths:
        name = p.stem
        try:
            module, evidence = ir.project(exe, p)
        except (subprocess.CalledProcessError, ValueError) as e:
            print(f'FAIL  {name}: the compiler refused it: {e}')
            bad += 1
            continue
        try:
            antt = Translate(module).module()
        except Outside as e:
            print(f'FAIL  {name}: the compiler accepts it, the model cannot express it: {e}')
            rows.append({'program': name, 'proved': False, 'outside': str(e)})
            bad += 1
            continue
        ok, log = prove(antt, work, name)
        if ok:
            print(f'pass  {name}: the prover accepts program-ok and main-never-null ({len(module.globals)} definitions)')
        else:
            print(f'FAIL  {name}: the prover refused the translation (log {work / name}.log)')
            print('\n'.join(log.splitlines()[:12]))
            bad += 1
        rows.append({'program': name, 'proved': ok, 'export': evidence})
    for case in sorted((here / 'programs/refused').glob('*.py')):
        bad += refused(case, work)
    print(json.dumps({'programs': rows, 'allProved': bad == 0}))
    if bad == 0:
        print('all as expected')
    return 1 if bad else 0


def refused(case, work):
    """A core no pass may produce must be refused, with the message its file names, by the translator or the prover."""
    spec = importlib.util.spec_from_file_location(case.stem, case)
    golden = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(golden)
    name = 'refused-' + case.stem
    want = (golden.REFUSED,) if isinstance(golden.REFUSED, str) else golden.REFUSED
    try:
        antt = Translate(golden.core()).module()
    except Outside as e:
        if all(w in str(e) for w in want):
            print(f'pass  refused by the translator: {case.stem}: {e}')
            return 0
        print(f'FAIL  {case.stem}: refused by the translator for another reason: {e}')
        return 1
    ok, log = prove(antt, work, name)
    if ok:
        print(f'FAIL  {case.stem}: the prover accepted a core that hands out null')
        return 1
    if all(w in log for w in want):
        print(f'pass  refused by the prover: {case.stem}: {" ".join(want)}')
        return 0
    print(f'FAIL  {case.stem}: refused for another reason (log {work / name}.log)')
    print('\n'.join(log.splitlines()[:12]))
    return 1


if __name__ == '__main__':
    sys.exit(main_())
