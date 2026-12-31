// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Lowering of generic programs, from tools/gaucho-data-emit (T414): each linked entry is already one
//! (definition, dictionary tuple); values share one tagged representation, and calls in tail position
//! run in one loop, so no method lookup and no deep stack remain.
// linked::link has already projected superclass evidence. Its indices distinguish
// (definition, dictionaries) and (instance, member), even for recursive calls.
// Erase ordinary type parameters here so e.g. one bind handles several payload
// types. No method name or dictionary lookup remains in the emitted program.
use crate::bindings::Ref;
use crate::check::{self, CDecl, Checker, FlatPat, C};
use crate::linked::Function;
use std::collections::HashMap;

const VALUES: &str = r#"#![dialect(Rust)]
use std::sync::Arc;
#[derive(Clone)]
enum V {
    U, N(usize), T(String), B(bool),
    // The standard library's fixed-width numbers and bytes.
    W8(u8), W32(u32), W64(u64), WI(i64), Y(Arc<Vec<u8>>),
    D(usize, Arc<Fields>), F(usize, usize, Arc<Fields>),
}
// Only the last owner drains the fields. Empty each child before its
// destructor runs, including closure environments and shared list tails.
struct Fields(Vec<V>);
impl Drop for Fields {
    fn drop(&mut self) {
        self.0.reverse();
        while let Some(value) = self.0.pop() {
            let child = match value {
                V::D(_, a) => a,
                V::F(_, _, a) => a,
                _ => continue,
            };
            if let Ok(mut fields) = Arc::try_unwrap(child) {
                while let Some(v) = fields.0.pop() { self.0.push(v); }
            }
        }
    }
}
impl V {
    fn nat(self) -> usize { match self { V::N(n) => n, _ => panic!("expected Nat") } }
    fn text(self) -> String { match self { V::T(t) => t, _ => panic!("expected Text") } }
    fn flag(self) -> bool { match self { V::B(b) => b, _ => panic!("expected Bool") } }
    fn w8(self) -> u8 { match self { V::W8(n) => n, _ => panic!("expected U8") } }
    fn w32(self) -> u32 { match self { V::W32(n) => n, _ => panic!("expected U32") } }
    fn w64(self) -> u64 { match self { V::W64(n) => n, _ => panic!("expected U64") } }
    fn wi(self) -> i64 { match self { V::WI(n) => n, _ => panic!("expected I64") } }
    fn bytes(self) -> Arc<Vec<u8>> { match self { V::Y(b) => b, _ => panic!("expected Bytes") } }
    fn show(self) -> String { match self { V::T(t) => t, V::N(n) => format!("{}", n), V::B(b) => format!("{}", b), _ => panic!("expected Text, Nat or Bool") } }
    fn same(self, other: V) -> bool {
        match (self, other) {
            (V::N(a), V::N(b)) => a == b,
            (V::T(a), V::T(b)) => a == b,
            (V::B(a), V::B(b)) => a == b,
            _ => panic!("expected Text, Nat or Bool"),
        }
    }
}
// A call in tail position is handed back to run's loop instead of nesting, so a chain of a million
// steps through bind, closures and recursion keeps one stack frame.
enum Step { D(V), J(usize, Vec<V>) }
fn run(s: Step) -> V {
    let mut s = s;
    loop {
        match s {
            Step::D(v) => return v,
            Step::J(i, a) => s = jump(i, a),
        }
    }
}
impl V { fn call(self, x: V) -> V { run(self.tcall(x)) } }
"#;

/// A function known by name, as jump numbers them: first the linked functions, then the constructors
/// by tag, then showNat. Given too few arguments it is V::F(usize::MAX, id, the arguments so far).
struct Known {
    id: usize,
    arity: usize,
}

struct Body<'a> {
    index: usize,
    checker: &'a Checker,
    graph: &'a [Function],
    f: &'a Function,
    /// Constructor -> its tag and number of fields.
    tags: &'a HashMap<String, (usize, usize)>,
}

/// main always takes its Unit, also when it is written without a parameter.
fn arity(graph: &[Function], target: usize) -> usize {
    let written = graph[target].body.params.len();
    if target == 0 { written.max(1) } else { written }
}

impl Body<'_> {
    fn known(&self, h: usize) -> Option<Known> {
        if let Some(&target) = self.f.functions.get(&h) {
            return Some(Known { id: target, arity: arity(self.graph, target) });
        }
        if let C::Con(k) = &self.checker.unit.core[h].0 {
            let &(tag, fields) = self.tags.get(k)?;
            return Some(Known { id: self.graph.len() + tag, arity: fields });
        }
        match self.f.body.refs.get(&h) {
            Some(Ref::Global(name)) if name == "showNat" => {
                Some(Known { id: self.graph.len() + self.tags.len(), arity: 1 })
            }
            _ => None,
        }
    }

    /// A host primitive called here, not a definition of the program's own with its name.
    fn host(&self, h: usize) -> Option<&str> {
        match self.f.body.refs.get(&h) {
            Some(Ref::Global(name)) if !self.f.functions.contains_key(&h) && check::host_arity(name).is_some() => Some(name),
            _ => None,
        }
    }

    fn call(&self, h: usize, args: &[usize]) -> String {
        if let Some(name) = self.host(h) {
            // program has refused any call that is not whole and any callback of another shape.
            if !name.starts_with("with") {
                let xs: Vec<String> = args.iter().map(|&x| self.expr(x)).collect();
                return format!("zh_{name}({})", xs.join(", "));
            }
            let body = match &self.checker.unit.core[args[0]].0 {
                C::Lam(_, inner) => format!("{{ let v{} = V::U; {} }}", self.f.body.binds[&args[0]], self.expr(*inner)),
                _ => format!("run(g{}(V::U))", self.f.functions[&args[0]]),
            };
            return crate::lower::tagged::lend(name, &body, self.tags);
        }
        let mut xs: Vec<String> = args.iter().map(|&x| self.expr(x)).collect();
        let mut code = if let Some(Known { id, arity }) = self.known(h) {
            if xs.len() < arity {
                return format!("V::F(usize::MAX, {id}usize, Arc::new(Fields(vec![{}])))", xs.join(", "));
            }
            let rest = xs.split_off(arity);
            let given = xs.join(", ");
            xs = rest;
            if id < self.graph.len() {
                format!("run(g{id}({given}))")
            } else if id < self.graph.len() + self.tags.len() {
                format!("V::D({}usize, Arc::new(Fields(vec![{given}])))", id - self.graph.len())
            } else {
                format!("V::T(format!(\"{{}}\", ({given}).nat()))")
            }
        } else {
            match (&self.checker.unit.core[h].0, self.f.body.refs.get(&h)) {
                (_, Some(Ref::Global(name))) if crate::check::library_arity(name).is_some() => {
                    let arity = crate::check::library_arity(name).unwrap();
                    let rest = xs.split_off(arity.min(xs.len()));
                    let code = format!("p_{name}({})", xs.join(", "));
                    xs = rest;
                    code
                }
                (C::Con(k), _) => format!("V::B({})", k == "True"),
                (_, Some(Ref::Local(s))) => format!("v{s}.clone()"),
                // Only print is left: program refuses the other primitives, and the checker a print
                // that is not given exactly one value.
                (_, Some(Ref::Global(_))) => {
                    return format!("{{ println!(\"{{}}\", ({}).show()); V::U }}", xs.join(", "));
                }
                _ => format!("({})", self.expr(h)),
            }
        };
        for x in xs {
            code.push_str(&format!(".call({x})"));
        }
        code
    }

    // A call in tail position: its arguments are evaluated now, the call itself is left to run's loop.
    // usize::MAX stands for applying a closure value to one argument.
    fn tcall(&self, h: usize, args: &[usize]) -> Option<String> {
        if let Some(Known { id, arity }) = self.known(h) {
            if args.len() == arity && id < self.graph.len() {
                let xs: Vec<String> = args.iter().map(|&x| self.expr(x)).collect();
                return Some(format!("Step::J({id}usize, vec![{}])", xs.join(", ")));
            }
            if args.len() <= arity {
                return None;
            }
            let (last, first) = args.split_last()?;
            return Some(format!("Step::J(usize::MAX, vec![{}, {}])", self.call(h, first), self.expr(*last)));
        }
        if args.is_empty() || matches!(self.checker.unit.core[h].0, C::Con(_)) {
            return None;
        }
        let mut f = match self.f.body.refs.get(&h) {
            Some(Ref::Local(s)) => format!("v{s}.clone()"),
            Some(Ref::Global(_)) => return None,
            None => format!("({})", self.expr(h)),
        };
        for &x in &args[..args.len() - 1] {
            f.push_str(&format!(".call({})", self.expr(x)));
        }
        Some(format!("Step::J(usize::MAX, vec![{f}, {}])", self.expr(args[args.len() - 1])))
    }

    fn texpr(&self, n: usize) -> String {
        let body = &self.f.body;
        let call = match &self.checker.unit.core[n].0 {
            C::Var(_) => self.tcall(n, &[]),
            C::App(h, args) => self.tcall(*h, args),
            _ => None,
        };
        if let Some(code) = call {
            return code;
        }
        match &self.checker.unit.core[n].0 {
            C::Let(_, x, y) => format!("{{ let v{} = {}; {} }}", body.binds[&n], self.expr(*x), self.texpr(*y)),
            C::Seq(x, y) => format!("{{ {}; {} }}", self.expr(*x), self.texpr(*y)),
            C::If(x, y, z) => format!("if ({}).flag() {{ {} }} else {{ {} }}", self.expr(*x), self.texpr(*y), self.texpr(*z)),
            C::Match(..) => self.matching(n, true),
            _ => format!("Step::D({})", self.expr(n)),
        }
    }

    fn expr(&self, n: usize) -> String {
        let body = &self.f.body;
        match &self.checker.unit.core[n].0 {
            C::Nat(k) => format!("V::N({k}usize)"),
            C::Text(t) => format!("V::T(String::from({t:?}))"),
            C::Unit => "V::U".into(),
            C::Bool(b) => format!("V::B({b})"),
            C::Var(_) | C::Con(_) => self.call(n, &[]),
            C::App(h, args) => self.call(*h, args),
            C::Lam(..) => {
                let copies: Vec<String> = body.captures[&n]
                    .iter()
                    .map(|s| format!("v{s}.clone()"))
                    .collect();
                format!(
                    "V::F({}usize, {n}usize, Arc::new(Fields(vec![{}])))",
                    self.index,
                    copies.join(", ")
                )
            }
            C::Let(_, x, y) => format!(
                "{{ let v{} = {}; {} }}",
                body.binds[&n],
                self.expr(*x),
                self.expr(*y)
            ),
            C::Seq(x, y) => format!("{{ {}; {} }}", self.expr(*x), self.expr(*y)),
            C::If(x, y, z) => format!(
                "if ({}).flag() {{ {} }} else {{ {} }}",
                self.expr(*x),
                self.expr(*y),
                self.expr(*z)
            ),
            C::Op(op, x, y) => {
                let a = self.expr(*x);
                let b = self.expr(*y);
                match op.as_str() {
                    "++" => format!("V::T(format!(\"{{}}{{}}\", ({a}).text(), ({b}).text()))"),
                    "-" => format!("V::N(({a}).nat().saturating_sub(({b}).nat()))"),
                    "+" | "*" => format!("V::N(({a}).nat() {op} ({b}).nat())"),
                    "<" => format!("V::B(({a}).nat() < ({b}).nat())"),
                    _ => format!("V::B(({a}).same({b}))"),
                }
            }
            C::Match(..) => self.matching(n, false),
        }
    }

    fn matching(&self, n: usize, tail: bool) -> String {
        let body = &self.f.body;
        let C::Match(x, arms) = &self.checker.unit.core[n].0 else { unreachable!() };
                let mut out = format!("{{ let z{n} = {}; match &z{n} {{ ", self.expr(*x));
                for (i, (p, rhs)) in arms.iter().enumerate() {
                    let slots = &body.arms[&n][i];
                    match p {
                        FlatPat::Var(..) => {
                            out.push_str("_ => { ");
                            if let Some(Some(s)) = slots.first() {
                                out.push_str(&format!("let v{s} = z{n}.clone(); "));
                            }
                        }
                        FlatPat::Con(k, ..) if k == "True" || k == "False" => {
                            out.push_str(&format!("V::B({}) => {{ ", k.to_lowercase()))
                        }
                        FlatPat::Con(k, ..) => {
                            out.push_str(&format!("V::D({}usize, fields) => {{ ", self.tags[k].0));
                            for (j, slot) in slots.iter().enumerate() {
                                if let Some(s) = slot {
                                    out.push_str(&format!("let v{s} = fields.0[{j}].clone(); "));
                                }
                            }
                        }
                    }
                    out.push_str(&format!("{} }} ", if tail { self.texpr(*rhs) } else { self.expr(*rhs) }));
                }
                out + "_ => panic!(\"invalid match\") } }"
    }
}

pub fn program(checker: &Checker, graph: &[Function]) -> Result<String, String> {
    for f in graph {
        let mut whole = std::collections::HashSet::new();
        for (node, _) in &checker.unit.core {
            let C::App(h, args) = node else { continue };
            let Some(Ref::Global(name)) = f.body.refs.get(h) else { continue };
            let callback = !name.starts_with("with")
                || args.first().is_some_and(|a| match &checker.unit.core[*a].0 {
                    C::Lam(..) => true,
                    _ => f.functions.get(a).is_some_and(|&t| arity(graph, t) == 1),
                });
            if check::host_arity(name) == Some(args.len()) && callback {
                whole.insert(*h);
            }
        }
        let mut nodes: Vec<usize> = f.body.refs.keys().copied().collect();
        nodes.sort_unstable();
        for n in nodes {
            if let Ref::Global(name) = &f.body.refs[&n] {
                if let Some(arity) = crate::check::library_arity(name) {
                    let given = checker.unit.core.iter().find_map(|(node, _)| match node {
                        C::App(h, xs) if *h == n => Some(xs.len()),
                        _ => None,
                    }).unwrap_or(0);
                    if given < arity {
                        return Err(format!("not lowered yet: {name} given fewer arguments than it takes, in a program that uses type classes"));
                    }
                    continue;
                }
                if !f.functions.contains_key(&n) && check::host_arity(name).is_some() {
                    if whole.contains(&n) {
                        continue;
                    }
                    return Err(format!("not lowered yet: {name} without all its arguments, or with a callback that is not a lambda or a named function"));
                }
                if !f.functions.contains_key(&n) && name != "print" && name != "showNat" {
                    return Err(format!("not lowered yet: {name} in a program that uses type classes"));
                }
            }
        }
    }
    let mut tags = HashMap::new();
    for decl in &checker.unit.decls {
        if let CDecl::Data(_, _, ctors, _) = decl {
            for k in ctors {
                let tag = tags.len();
                tags.insert(k.name.clone(), (tag, k.fields.len()));
            }
        }
    }
    let mut out = String::from(VALUES);
    if crate::lower::tagged::used(graph) {
        out.push_str(&crate::lower::tagged::adapter(checker, &tags));
    }
    // The same lambda can occur in different specialisations. Its enclosing
    // graph index determines which direct method calls appear in its body.
    let mut apply = String::from("impl V { fn tcall(self, x: V) -> Step { match self { ");
    let mut jump = String::from("fn jump(i: usize, a: Vec<V>) -> Step { match i { ");
    for (i, f) in graph.iter().enumerate() {
        let emit = Body {
            index: i,
            checker,
            graph,
            f,
            tags: &tags,
        };
        let mut nodes: Vec<usize> = f.body.captures.keys().copied().collect();
        nodes.sort_unstable();
        for n in nodes {
            let C::Lam(_, rhs) = checker.unit.core[n].0 else { continue };
            apply.push_str(&format!(
                "V::F({i}usize, {n}usize, env) => {{ let v{} = x; ",
                f.body.binds[&n]
            ));
            for (j, s) in f.body.captures[&n].iter().enumerate() {
                apply.push_str(&format!("let v{s} = env.0[{j}].clone(); "));
            }
            apply.push_str(&format!("{} }}\n", emit.texpr(rhs)));
        }
        let mut params: Vec<String> = f.body.params.iter().map(|s| format!("v{s}: V")).collect();
        if params.len() < arity(graph, i) {
            params.push(String::from("_: V"));
        }
        out.push_str(&format!(
            "fn g{i}({}) -> Step {{ {} }}\n",
            params.join(", "),
            emit.texpr(f.root)
        ));
        let xs: Vec<String> = (0..params.len()).map(|j| format!("a[{j}].clone()")).collect();
        jump.push_str(&format!("{i} => g{i}({}), ", xs.join(", ")));
    }
    out.push_str(&apply);
    // Named functions given fewer arguments than they take: keep them until the last one arrives.
    let partial = out.contains("V::F(usize::MAX, ");
    if partial {
        out.push_str(
            "V::F(usize::MAX, i, env) => { let mut a = env.0.clone(); a.push(x); \
             if a.len() < arity(i) { Step::D(V::F(usize::MAX, i, Arc::new(Fields(a)))) } else { jump(i, a) } }\n",
        );
        let mut arities = String::from("fn arity(i: usize) -> usize { match i { ");
        for i in 0..graph.len() {
            arities.push_str(&format!("{i} => {}, ", arity(graph, i)));
        }
        let mut fields: Vec<(usize, usize)> = tags.values().copied().collect();
        fields.sort_unstable();
        for (tag, count) in fields {
            if count > 0 {
                let id = graph.len() + tag;
                arities.push_str(&format!("{id} => {count}, "));
                jump.push_str(&format!("{id} => Step::D(V::D({tag}usize, Arc::new(Fields(a)))), "));
            }
        }
        let show = graph.len() + tags.len();
        jump.push_str(&format!("{show} => Step::D(V::T(format!(\"{{}}\", a[0].clone().nat()))), "));
        jump = format!("{arities}_ => 1 }} }}\n{jump}");
    }
    out.push_str("_ => panic!(\"expected function\") } } }\n");
    out.push_str(&jump);
    out.push_str("_ => a[0].clone().tcall(a[1].clone()) } }\n");
    if graph.iter().any(|f| f.body.refs.values().any(|r| matches!(r, Ref::Global(k) if crate::check::library_arity(k).is_some()))) {
        out.push_str(&library(graph, &tags)?);
        // Arrays, maps and sets hold shared values, which then need an order of their own as keys.
        out = out.replacen("    D(usize, Arc<Fields>),", "    A(zstd::Array<V>), M(zstd::Map<V, V>), S(zstd::Set<V>),\n    D(usize, Arc<Fields>),", 1);
        out.push_str(ORDER);
    }
    Ok(out + "fn main() { run(g0(V::U)); }\n")
}

/// The order of shared values as keys of maps and sets and in arrayDistinct: first by kind, then within
/// one kind by value, data by constructor tag then fields in turn. The checker gives one key type per
/// map, so values of different kinds never meet; functions and collections are not keys.
const ORDER: &str = r#"use std::cmp::Ordering;
impl V {
    fn kind(&self) -> usize {
        match self { V::U => 0, V::N(_) => 1, V::T(_) => 2, V::B(_) => 3, V::W8(_) => 4, V::W32(_) => 5, V::W64(_) => 6, V::WI(_) => 7, V::Y(_) => 8, V::D(..) => 9, _ => 10 }
    }
    fn order(&self, o: &V) -> Ordering {
        match (self, o) {
            (V::U, V::U) => Ordering::Equal,
            (V::N(a), V::N(b)) => a.cmp(b),
            (V::T(a), V::T(b)) => a.cmp(b),
            (V::B(a), V::B(b)) => a.cmp(b),
            (V::W8(a), V::W8(b)) => a.cmp(b),
            (V::W32(a), V::W32(b)) => a.cmp(b),
            (V::W64(a), V::W64(b)) => a.cmp(b),
            (V::WI(a), V::WI(b)) => a.cmp(b),
            (V::Y(a), V::Y(b)) => a.cmp(b),
            (V::D(t, a), V::D(u, b)) => match t.cmp(u) {
                Ordering::Equal => {
                    let mut r = Ordering::Equal;
                    for (x, y) in a.0.iter().zip(b.0.iter()) {
                        r = x.order(y);
                        if r != Ordering::Equal { break; }
                    }
                    r
                }
                r => r,
            },
            _ if self.kind() == 10 || o.kind() == 10 => panic!("a function, array, map or set used as a key"),
            _ => self.kind().cmp(&o.kind()),
        }
    }
}
impl PartialEq for V { fn eq(&self, o: &V) -> bool { self.order(o) == Ordering::Equal } }
impl Eq for V {}
impl PartialOrd for V { fn partial_cmp(&self, o: &V) -> Option<Ordering> { Some(self.order(o)) } }
impl Ord for V { fn cmp(&self, o: &V) -> Ordering { self.order(o) } }
impl V {
    fn arr(self) -> zstd::Array<V> { match self { V::A(a) => a, _ => panic!("expected Array") } }
    fn map(self) -> zstd::Map<V, V> { match self { V::M(m) => m, _ => panic!("expected Map") } }
    fn set(self) -> zstd::Set<V> { match self { V::S(s) => s, _ => panic!("expected Set") } }
}
"#;

/// A written type without the parentheses around it.
fn bare(ty: &str) -> &str {
    let t = ty.trim();
    match t.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
        Some(inner) => inner.trim(),
        None => t,
    }
}

/// A type variable of a library signature (a, k, v): its values stay shared.
fn variable(ty: &str) -> bool {
    ty.chars().next().is_some_and(|c| c.is_ascii_lowercase())
}

/// The library runtime with the enums it answers in, and one function per primitive the program calls that
/// takes and gives shared values.
fn library(graph: &[Function], tags: &HashMap<String, (usize, usize)>) -> Result<String, String> {
    let mut out = String::from(
        "#[derive(Clone)] enum D_Option<T> { None, Some(T) }\n\
         #[derive(Clone)] enum D_Order { Less, Equal, Greater }\n\
         #[derive(Clone)] enum D_TextError { InvalidUtf8(usize), InvalidCodePoint(usize) }\n\
         #[derive(Clone)] enum D_NumberError { Overflow, DivideByZero, ShiftTooLarge, OutOfRange }\n",
    );
    out.push_str(include_str!("runtime/std.rt"));
    out.push_str("zstd_pure!();\n");
    let mut names: Vec<&String> = graph
        .iter()
        .flat_map(|f| f.body.refs.values())
        .filter_map(|r| match r {
            Ref::Global(k) if crate::check::library_arity(k).is_some() => Some(k),
            _ => None,
        })
        .collect();
    names.sort();
    names.dedup();
    for name in names {
        let (inputs, answer) = crate::check::library_signature(name).ok_or(format!("the primitive {name}"))?;
        let params: Vec<String> = (0..inputs.len()).map(|i| format!("a{i}: V")).collect();
        let args = inputs.iter().enumerate().map(|(i, t)| take(t, &format!("a{i}"))).collect::<Result<Vec<_>, _>>()?;
        out.push_str(&format!(
            "fn p_{name}({}) -> V {{ let r = zstd::{name}({}); {} }}\n",
            params.join(", "),
            args.join(", "),
            give(&answer, "r", tags)?
        ));
    }
    Ok(out)
}

/// A shared value as the Rattle value of written type `ty`.
fn take(ty: &str, v: &str) -> Result<String, String> {
    let ty = bare(ty);
    if variable(ty) {
        return Ok(v.to_string());
    }
    let m = match ty.split(' ').next().unwrap_or(ty) {
        "Array" => "arr",
        "Map" => "map",
        "Set" => "set",
        "Nat" => "nat",
        "Text" => "text",
        "Bool" => "flag",
        "U8" => "w8",
        "U32" => "w32",
        "U64" => "w64",
        "I64" => "wi",
        "Bytes" => "bytes",
        _ => return Err(format!("not lowered yet: a library argument of type {ty} in a program that uses type classes")),
    };
    Ok(format!("{v}.{m}()"))
}

/// The Rattle value `v` of written type `ty` as a shared value.
fn give(ty: &str, v: &str, tags: &HashMap<String, (usize, usize)>) -> Result<String, String> {
    let tag = |k: &str| tags.get(k).map(|t| t.0).ok_or(format!("the constructor {k}, which the library needs"));
    let data = |k: &str, fields: &str| -> Result<String, String> {
        Ok(format!("V::D({}usize, Arc::new(Fields(vec![{fields}])))", tag(k)?))
    };
    let enumeration = |name: &str, ks: &[&str]| -> Result<String, String> {
        let mut arms = String::new();
        for k in ks {
            arms.push_str(&format!("D_{name}::{k} => {}, ", data(k, "")?));
        }
        Ok(format!("match {v} {{ {arms} }}"))
    };
    let ty = bare(ty);
    if variable(ty) {
        return Ok(v.to_string());
    }
    Ok(match ty {
        _ if ty.starts_with("Array ") => format!("V::A({v})"),
        _ if ty.starts_with("Map ") => format!("V::M({v})"),
        _ if ty.starts_with("Set ") => format!("V::S({v})"),
        "Nat" => format!("V::N({v})"),
        "Text" => format!("V::T({v})"),
        "Bool" => format!("V::B({v})"),
        "U8" => format!("V::W8({v})"),
        "U32" => format!("V::W32({v})"),
        "U64" => format!("V::W64({v})"),
        "I64" => format!("V::WI({v})"),
        "Bytes" => format!("V::Y({v})"),
        "Order" => enumeration("Order", &["Less", "Equal", "Greater"])?,
        "NumberError" => enumeration("NumberError", &["Overflow", "DivideByZero", "ShiftTooLarge", "OutOfRange"])?,
        "TextError" => format!(
            "match {v} {{ D_TextError::InvalidUtf8(n) => {}, D_TextError::InvalidCodePoint(n) => {} }}",
            data("InvalidUtf8", "V::N(n)")?,
            data("InvalidCodePoint", "V::N(n)")?
        ),
        _ => {
            let (head, rest) = ty.split_once(' ').ok_or(format!("not lowered yet: a library answer of type {ty}"))?;
            match head {
                "Option" => format!(
                    "match {v} {{ D_Option::Some(x) => {}, D_Option::None => {} }}",
                    data("Some", &give(rest, "x", tags)?)?,
                    data("None", "")?
                ),
                "Result" => {
                    let (e, a) = rest.split_once(' ').ok_or(format!("the library answer {ty}"))?;
                    format!(
                        "match {v} {{ Ok(x) => {}, Err(x) => {} }}",
                        data("Ok", &give(a, "x", tags)?)?,
                        data("Err", &give(e, "x", tags)?)?
                    )
                }
                _ => return Err(format!("not lowered yet: a library answer of type {ty}")),
            }
        }
    })
}
