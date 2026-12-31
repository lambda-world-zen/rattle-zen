// Build with export.sh against the same Gaucho sources as the native driver.
mod bindings;
mod capture;
mod linked;
mod lower;
mod optimise;
mod specialise;
mod syntax;
use bindings::Ref;
use check::{Checker, FlatPat, Target, C};
use linked::Function;
use optimise::fusion;
use std::fmt::Write;

fn q(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' | '\\' => {
                out.push('\\');
                out.push(ch)
            }
            c if c < ' ' => write!(out, "\\u{:04x}", c as u32).unwrap(),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
fn array(items: impl Iterator<Item = String>) -> String {
    format!("[{}]", items.collect::<Vec<_>>().join(","))
}
mod check {
    include!("check.rs");
    use super::{array, q};
    impl Checker {
        fn typ(&self, t: usize) -> String {
            match &self.ty[self.walk(t)] {
                T::Con(s) => q(s),
                T::Rigid(i) => format!(r#"["v",{i}]"#),
                T::Meta(i) => format!(r#"["m",{i}]"#),
                T::App(x, y) => format!(r#"["app",{},{}]"#, self.typ(*x), self.typ(*y)),
                T::Fun(x, y, _) => format!(r#"["fn",{},{}]"#, self.typ(*x), self.typ(*y)),
            }
        }
        pub fn annotation(&self, n: usize) -> String {
            self.exprty
                .get(n)
                .copied()
                .flatten()
                .map(|t| self.typ(t))
                .unwrap_or("null".into())
        }
        pub fn signature(&self, t: &Target) -> String {
            self.typ(match t {
                Target::Def(n) => self.sigs.iter().find(|x| &x.0 == n).unwrap().1.ty,
                Target::Method { instance, member } => {
                    self.instances[*instance].1.members[*member].1.ty
                }
            })
        }
        pub fn constraints(&self, f: &crate::linked::Function) -> String {
            let Target::Def(name) = &f.target else {
                return "[]".into();
            };
            let scheme = &self.sigs.iter().find(|x| &x.0 == name).unwrap().1;
            assert_eq!(scheme.given.len(), f.dictionaries.len());
            let types = |xs: &Vec<usize>| array(xs.iter().map(|i| self.typ(*i)));
            array(
                scheme
                    .given
                    .iter()
                    .zip(&f.dictionaries)
                    .map(|((class, args, _), id)| {
                        let ((selected, _), instance) = &self.instances[*id];
                        assert_eq!(class, selected);
                        format!("[{},{}]", types(args), types(&instance.args))
                    }),
            )
        }
        pub fn declarations(&self) -> String {
            let mut names: Vec<_> = self.datas.keys().collect();
            names.sort();
            array(names.into_iter().map(|name| {
                let (params, variants) = &self.datas[name];
                let types = |xs: &Vec<usize>| array(xs.iter().map(|i| self.typ(*i)));
                format!(
                    "[{},{},{}]",
                    q(name),
                    types(params),
                    array(variants.iter().map(|(tag, fields)| format!(
                        "[{},{}]",
                        q(tag),
                        types(fields)
                    )))
                )
            }))
        }
    }
}

// Node = [arena index, pre-fusion type hint, operation, ...operands].
// Rewrites can change a hint. The consumer derives types again on the final tree.
fn node(c: &Checker, f: &Function, p: &fusion::Plan, n: usize) -> String {
    let go = |i| node(c, f, p, i);
    let body = &f.body;
    let op = match &c.unit.core[n].0 {
        C::Nat(x) => format!(r#""nat",{x}"#),
        C::Bool(x) => format!(r#""bool",{x}"#),
        C::Text(x) => format!(r#""text",{}"#, q(x)),
        C::Unit => q("unit"),
        C::Con(x) => format!(r#""con",{}"#, q(x)),
        C::Var(_) => match &body.refs[&n] {
            Ref::Local(s) => format!(r#""local",{s}"#),
            Ref::Global(x) => match f.functions.get(&n) {
                Some(i) => format!(r#""global",{i}"#),
                None => format!(r#""intrinsic",{}"#, q(x)),
            },
        },
        C::App(h, args) => format!(r#""app",{},{}"#, go(*h), array(args.iter().map(|i| go(*i)))),
        C::Lam(_, b) => format!(r#""lam",{},{}"#, body.binds[&n], go(*b)),
        C::Let(_, a, b) => format!(r#""let",{},{},{}"#, body.binds[&n], go(*a), go(*b)),
        C::Seq(a, b) => format!(r#""seq",{},{}"#, go(*a), go(*b)),
        C::If(a, b, d) => format!(r#""if",{},{},{}"#, go(*a), go(*b), go(*d)),
        C::Op(x, a, b) => format!(r#""op",{},{},{}"#, q(x), go(*a), go(*b)),
        C::Match(a, arms) => {
            let branches = array(arms.iter().enumerate().map(|(j, (pat, b))| {
                let tag = match pat {
                    FlatPat::Var(..) => "null".into(),
                    FlatPat::Con(x, ..) => q(x),
                };
                let slots = array(
                    body.arms[&n][j]
                        .iter()
                        .map(|x| x.map(|s| s.to_string()).unwrap_or("null".into())),
                );
                format!("[{tag},{slots},{}]", go(*b))
            }));
            let pass = p.passthrough.get(&n).map(|x| q(x)).unwrap_or("null".into());
            format!(r#""match",{},{branches},{pass}"#, go(*a))
        }
    };
    format!("[{n},{},{op}]", c.annotation(n))
}
fn main() -> Result<(), String> {
    let paths: Vec<_> = std::env::args().skip(1).collect();
    if paths.len() != 3 {
        return Err("expected PRELUDE CONCURRENT PROGRAM".into());
    }
    let mut files = vec![];
    for (i, path) in paths.iter().enumerate() {
        files.push((
            path.clone(),
            std::fs::read_to_string(path).map_err(|e| e.to_string())?,
            i < 2,
        ));
    }
    let (mut c, mut graph) = lower::prepare(&files)?;
    if lower::io::uses_io(&graph) {
        return Err("Io outside sequential proof".into());
    }
    let mut functions = vec![];
    for i in 0..graph.len() {
        let target = graph[i].target.clone();
        let mut plan = fusion::Plan::default();
        let mut limit = "null".to_string();
        if let Target::Def(name) = &target {
            if !fusion::run(&c, &target) {
                match lower::optimise_body(&mut c, &mut graph, i, name) {
                    Ok(p) => plan = p,
                    Err(e) => limit = q(&e),
                }
            }
        }
        let f = &graph[i];
        let name = match target {
            Target::Def(n) => n,
            Target::Method { instance, member } => format!("#{instance}.{member}"),
        };
        functions.push(format!(
            r#"{{"name":{},"dicts":{:?},"constraints":{},"params":{:?},"type":{},"fusion_limit":{},"body":{}}}"#,
            q(&name),
            f.dictionaries,
            c.constraints(f),
            f.body.params,
            c.signature(&f.target),
            limit,
            node(&c, f, &plan, f.root)
        ));
    }
    println!(
        r#"{{"format":"gaucho-core-v1","data":{},"functions":{}}}"#,
        c.declarations(),
        array(functions.into_iter())
    );
    Ok(())
}
