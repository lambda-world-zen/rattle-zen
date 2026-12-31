// Gaucho's checker: rich patterns compiled by a pattern matrix into flat matches, then kinds, types, classes,
// instances and abilities, with the same refusals, in the same order and words, as the bootstrap compiler
// (lang/compiler/patterns/matrix.py and the Program of lang/compiler/hkt/rzc.py). Unknown types are numbered as
// the bootstrap numbers them, so a message naming ?7 names the same unknown in both.
// Ordinary Rust: rustc checks this file as it is, and the Rattle fork builds it with its Rust dialect.

use crate::syntax::{self, At, Decl, Expr, KindSyn, Lit, Pat, TySyn};
use std::collections::{BTreeSet, HashMap};

/// Where a refusal points: a place in one of the files, or the program as a whole.
#[derive(Clone, Copy, Debug)]
pub enum Loc {
    At(At),
    Program,
}

pub struct Refused {
    pub loc: Loc,
    pub message: String,
}

type R<T> = Result<T, Refused>;

fn no<T>(at: At, message: String) -> R<T> {
    Err(Refused { loc: Loc::At(at), message })
}

// ---------------------------------------------------------------- the checker's expressions, after the matrix

#[derive(Clone, Debug)]
pub enum FlatPat {
    Var(String, At),
    Con(String, Vec<(String, At)>, At),
}

#[derive(Clone, Debug)]
pub enum C {
    Nat(u64),
    Text(String),
    Bool(bool),
    Unit,
    Var(String),
    Con(String),
    App(usize, Vec<usize>),
    Lam(String, usize),
    Let(String, usize, usize),
    Seq(usize, usize),
    If(usize, usize, usize),
    Op(String, usize, usize),
    Match(usize, Vec<(FlatPat, usize)>),
}

#[derive(Clone, Debug)]
pub struct CDef {
    pub name: String,
    pub params: Vec<(String, At)>,
    pub body: usize,
    pub at: At,
}

#[derive(Clone, Debug)]
pub enum CDecl {
    Sig(String, syntax::Scheme, At),
    Data(String, Vec<String>, Vec<syntax::Ctor>, At),
    Class(String, Vec<(String, usize)>, Vec<String>, Vec<syntax::Method>, At),
    Instance(String, Vec<usize>, Vec<CDef>, At),
    Def(CDef),
}

/// Declarations of every file, their syntax arenas, and the checker's expressions.
pub struct Unit {
    pub src: syntax::Program,
    pub decls: Vec<CDecl>,
    pub core: Vec<(C, At)>,
}

impl Unit {
    fn node(&mut self, c: C, at: At) -> usize {
        self.core.push((c, at));
        self.core.len() - 1
    }
    /// A fresh copy of a subtree, so each copy gets its own types.
    pub fn copy(&mut self, e: usize) -> usize {
        let (c, at) = self.core[e].clone();
        let c = match c {
            C::App(h, args) => {
                let h = self.copy(h);
                C::App(h, args.into_iter().map(|a| self.copy(a)).collect())
            }
            C::Lam(n, b) => C::Lam(n, self.copy(b)),
            C::Let(n, v, b) => {
                let v = self.copy(v);
                C::Let(n, v, self.copy(b))
            }
            C::Seq(a, b) => {
                let a = self.copy(a);
                C::Seq(a, self.copy(b))
            }
            C::If(a, b, d) => {
                let a = self.copy(a);
                let b = self.copy(b);
                C::If(a, b, self.copy(d))
            }
            C::Op(o, a, b) => {
                let a = self.copy(a);
                C::Op(o, a, self.copy(b))
            }
            C::Match(s, arms) => {
                let s = self.copy(s);
                C::Match(s, arms.into_iter().map(|(p, b)| (p, self.copy(b))).collect())
            }
            other => other,
        };
        self.node(c, at)
    }
}

// ---------------------------------------------------------------- patterns as the matrix sees them

#[path = "matrix.rs"]
mod matrix;
use matrix::{Lit as L, MatchError, Node, Pat as Resolved, Test};

struct Sigs {
    table: matrix::Sigs,
    ids: HashMap<String, usize>,
    names: Vec<String>,
    types: Vec<String>,
}

impl Sigs {
    fn new(decls: &[CDecl]) -> Sigs {
        let mut s = Sigs {
            table: matrix::Sigs { ctors: Vec::new(), types: Vec::new() },
            ids: HashMap::new(), names: Vec::new(), types: Vec::new(),
        };
        s.add("Bool", vec![("True", 0), ("False", 0)]);
        s.add("Unit", vec![("()", 0)]);
        for d in decls {
            if let CDecl::Data(name, _, ctors, _) = d {
                s.add(name, ctors.iter().map(|c| (c.name.as_str(), c.fields.len())).collect());
            }
        }
        s
    }

    fn add(&mut self, name: &str, constructors: Vec<(&str, usize)>) {
        let ty = self.types.len();
        self.types.push(name.to_string());
        let mut ids = Vec::new();
        for (c, arity) in constructors {
            let id = self.names.len();
            self.ids.entry(c.to_string()).or_insert(id);
            self.names.push(c.to_string());
            self.table.ctors.push(matrix::Ctor { ty, arity });
            ids.push(id);
        }
        self.table.types.push(ids);
    }

    fn resolve(&self, p: &P, plan: &mut Plan, at: At, path: &[usize]) -> R<Resolved> {
        let w = p.at().unwrap_or(at);
        Ok(match p {
            P::Wild(_) => Resolved::Wild,
            P::Var(n, _) if n == "_" => Resolved::Wild,
            P::Var(n, _) | P::As(n, _, _) => {
                let id = plan.names.len();
                plan.names.push((n.clone(), w));
                let inner = match p {
                    P::As(_, q, _) => self.resolve(q, plan, at, path)?,
                    _ => Resolved::Wild,
                };
                Resolved::As(id, vec![inner])
            }
            P::Lit(l, _) => {
                let ty = if matches!(l, L::Nat(_)) { "Nat" } else { "Text" };
                plan.column(path, ty, None, w);
                Resolved::Lit(l.clone())
            }
            P::Or(qs, _) => Resolved::Or(qs.iter().map(|q| self.resolve(q, plan, at, path)).collect::<R<_>>()?),
            P::Con(n, qs, _) => {
                let Some(&id) = self.ids.get(n) else { return no(w, format!("unknown constructor {n}")) };
                let want = self.table.ctors[id].arity;
                if want != qs.len() {
                    return no(w, format!("{n} has {want} field(s), the pattern names {}", qs.len()));
                }
                plan.column(path, &self.types[self.table.ctors[id].ty], Some(n), w);
                let mut fields = Vec::new();
                for (i, q) in qs.iter().enumerate() {
                    let mut sub = path.to_vec();
                    sub.extend([id, i]);
                    fields.push(self.resolve(q, plan, at, &sub)?);
                }
                Resolved::Con(id, fields)
            }
        })
    }

    fn show(&self, p: &Resolved, top: bool) -> String {
        match p {
            Resolved::Lit(L::Text(s)) => format!("\"{s}\""),
            Resolved::Lit(L::Nat(n)) => n.to_string(),
            Resolved::Con(id, qs) => {
                let mut s = self.names[*id].clone();
                for q in qs { s.push(' '); s.push_str(&self.show(q, false)); }
                if top || qs.is_empty() { s } else { format!("({s})") }
            }
            _ => String::from("_"),
        }
    }
}

#[derive(Default)]
struct Plan {
    // The constructor path distinguishes fields in unrelated branches.
    columns: HashMap<Vec<usize>, (String, At)>,
    conflict: Option<Refused>,
    rows: Vec<matrix::Row>,
    names: Vec<(String, At)>,
}

impl Plan {
    fn column(&mut self, path: &[usize], ty: &str, ctor: Option<&str>, at: At) {
        let (first, start) = self.columns.entry(path.to_vec()).or_insert_with(|| (ty.to_string(), at));
        if first == ty || self.conflict.is_some() { return; }
        let literal = matches!(first.as_str(), "Nat" | "Text");
        let (where_, message) = match (literal, ctor) {
            (false, Some(n)) => (at, format!("{n} is not a constructor of {first}, as the other patterns in its column are")),
            (true, None) => (*start, String::from("one column mixes Nat and Text literals")),
            _ => (*start, String::from("one column mixes constructors and literals")),
        };
        self.conflict = Some(Refused { loc: Loc::At(where_), message });
    }
}

#[derive(Clone, Debug)]
enum P {
    Wild(Option<At>),
    Var(String, At),
    Con(String, Vec<P>, Option<At>),
    Lit(L, Option<At>),
    Or(Vec<P>, Option<At>),
    As(String, Box<P>, At),
}

impl P {
    fn at(&self) -> Option<At> {
        match self {
            P::Wild(w) | P::Con(_, _, w) | P::Lit(_, w) | P::Or(_, w) => *w,
            P::Var(_, w) | P::As(_, _, w) => Some(*w),
        }
    }
}

fn names(p: &P) -> Vec<(String, At)> {
    match p {
        P::Var(n, w) => if n == "_" { vec![] } else { vec![(n.clone(), *w)] },
        P::As(n, q, w) => [vec![(n.clone(), *w)], names(q)].concat(),
        P::Con(_, qs, _) => qs.iter().flat_map(names).collect(),
        P::Or(qs, _) => names(&qs[0]),
        _ => vec![],
    }
}

fn walk_pat<'a>(p: &'a P, out: &mut Vec<&'a P>) {
    out.push(p);
    match p {
        P::Con(_, qs, _) | P::Or(qs, _) => qs.iter().for_each(|q| walk_pat(q, out)),
        P::As(_, q, _) => walk_pat(q, out),
        _ => {}
    }
}

/// Each name once in a row; both sides of an | bind the same names.
fn check_names(pats: &[P]) -> R<()> {
    let mut seen: Vec<String> = Vec::new();
    for p in pats {
        for (n, w) in names(p) {
            if seen.contains(&n) {
                return no(w, format!("{n} is named twice in one pattern"));
            }
            seen.push(n);
        }
        let mut all = Vec::new();
        walk_pat(p, &mut all);
        for q in all {
            if let P::Or(alts, _) = q {
                let sorted = |a: &P| {
                    let mut v: Vec<String> = names(a).into_iter().map(|x| x.0).collect();
                    v.sort();
                    v
                };
                let first = sorted(&alts[0]);
                for a in &alts[1..] {
                    if sorted(a) != first {
                        return no(a.at().unwrap(), String::from("both sides of | must name the same values"));
                    }
                }
            }
        }
    }
    Ok(())
}

struct Tree {
    decision: matrix::Decision,
    names: Vec<(String, At)>,
    arms: Vec<(Option<usize>, usize)>,
    at: At,
}

struct Matrix<'a> {
    sigs: Sigs,
    n: usize,
    unit: &'a mut Unit,
}

impl<'a> Matrix<'a> {
    fn fresh(&mut self) -> String {
        self.n += 1;
        format!("'p{}", self.n) // no source name starts with a quote, so it never meets a written one
    }
    fn var(&mut self, name: &str, at: At) -> usize {
        self.unit.node(C::Var(name.to_string()), at)
    }

    fn rows_of(&self, pats: &[Vec<P>], at: At, what: &str, guards: &[bool], call: Option<&str>) -> R<Plan> {
        for ps in pats { check_names(ps)?; }
        let mut plan = Plan::default();
        for (i, ps) in pats.iter().enumerate() {
            let resolved = ps.iter().enumerate().map(|(i, p)| self.sigs.resolve(p, &mut plan, at, &[i])).collect::<R<_>>()?;
            plan.rows.push(matrix::Row { pats: resolved, guarded: guards.get(i).copied().unwrap_or(false) });
        }
        let width = pats.first().map(|ps| ps.len()).unwrap_or(1);
        let start = |i: usize| pats[i].first().and_then(P::at).unwrap_or(at);
        match matrix::check(&self.sigs.table, &plan.rows, width) {
            Ok(()) => {}
            Err(MatchError::Unreachable(i)) => return no(start(i), String::from("this arm can never be reached")),
            Err(MatchError::DeadAlternative { row, column, alt }) => {
                let mut p = &pats[row][column];
                while let P::As(_, inner, _) = p { p = inner; }
                let w = match p { P::Or(xs, _) => xs[alt].at(), _ => None };
                return no(w.unwrap_or(start(row)), String::from("this alternative can never match: an earlier pattern takes it"));
            }
            Err(MatchError::Missing(w)) => {
                let mut parts: Vec<String> = call.map(|c| vec![c.to_string()]).unwrap_or_default();
                parts.extend(w.iter().map(|p| self.sigs.show(p, w.len() == 1 && call.is_none())));
                return no(at, format!("{what} not cover {}: every case is handled, there is no default value", parts.join(" ")));
            }
            // Flat matches retain source order for the type checker's more specific error.
            // Rich matches diagnose the conflicting column when building the tree.
            Err(MatchError::Mixed) => {}
            Err(_) => return no(at, String::from("invalid resolved constructor")),
        }
        Ok(plan)
    }

    fn tree(&mut self, occs: &[String], plan: Plan, arms: Vec<(Option<usize>, usize)>, at: At) -> R<usize> {
        if let Some(error) = plan.conflict { return Err(error); }
        let decision = match matrix::compile(&self.sigs.table, &plan.rows) {
            Ok(d) => d,
            Err(MatchError::Mixed) => return no(at, String::from("one column mixes constructors and literals")),
            Err(_) => return no(at, String::from("invalid resolved pattern")),
        };
        let mut paths = HashMap::new();
        for (i, occ) in occs.iter().enumerate() { paths.insert(vec![i], occ.clone()); }
        let tree = Tree { decision, names: plan.names, arms, at };
        self.emit(&tree, tree.decision.root, &mut paths)
    }

    fn emit(&mut self, tree: &Tree, id: usize, paths: &mut HashMap<Vec<usize>, String>) -> R<usize> {
        let at = tree.at;
        match &tree.decision.nodes[id] {
            Node::Fail => no(at, String::from("internal: a case reached no arm after the coverage check")),
            Node::Arm { row, binds, next, .. } => {
                let (guard, body) = tree.arms[*row];
                let bind = |m: &mut Self, e| {
                    let mut out = m.unit.copy(e);
                    for (name, path) in binds.iter().rev() {
                        let (n, w) = &tree.names[*name];
                        let v = m.var(&paths[path], *w);
                        out = m.unit.node(C::Let(n.clone(), v, out), *w);
                    }
                    out
                };
                let yes = bind(self, body);
                if let Some(g) = guard {
                    // The next arm is outside this pattern's lexical scope.
                    let cond = bind(self, g);
                    let rest = self.emit(tree, *next, paths)?;
                    Ok(self.unit.node(C::If(cond, yes, rest), self.unit.core[g].1))
                } else { Ok(yes) }
            }
            Node::Switch { at: path, cases, default } => {
                let occ = paths[path].clone();
                let fallback = |m: &mut Self, paths: &mut HashMap<Vec<usize>, String>| match default {
                    Some(d) => m.emit(tree, *d, paths),
                    None => no(at, String::from("missing default branch")),
                };
                if matches!(cases.first(), Some((Test::Lit(_), _))) {
                    let mut out = fallback(self, paths)?;
                    for (test, child) in cases.iter().rev() {
                        let value = match test {
                            Test::Lit(L::Nat(n)) => C::Nat(*n),
                            Test::Lit(L::Text(s)) => C::Text(s.clone()),
                            _ => unreachable!(),
                        };
                        let left = self.var(&occ, at);
                        let right = self.unit.node(value, at);
                        let test = self.unit.node(C::Op(String::from("=="), left, right), at);
                        let yes = self.emit(tree, *child, paths)?;
                        out = self.unit.node(C::If(test, yes, out), at);
                    }
                    return Ok(out);
                }
                let mut arms = Vec::new();
                let mut typ = None;
                for (test, child) in cases {
                    let Test::Con(c) = test else { unreachable!() };
                    let ctor = &self.sigs.table.ctors[*c];
                    typ = Some(ctor.ty);
                    let mut fields = Vec::new();
                    let arity = ctor.arity;
                    for k in 0..arity {
                        let mut field = path.clone();
                        field.push(k);
                        let name = self.fresh();
                        paths.insert(field, name.clone());
                        fields.push((name, at));
                    }
                    let body = self.emit(tree, *child, paths)?;
                    arms.push((FlatPat::Con(self.sigs.names[*c].clone(), fields, at), body));
                }
                if default.is_some() {
                    arms.push((FlatPat::Var(String::from("_"), at), fallback(self, paths)?));
                }
                let scrut = self.var(&occ, at);
                let out = match typ.map(|t| self.sigs.types[t].as_str()) {
                    Some("Unit") => C::Seq(scrut, arms[0].1),
                    Some("Bool") => {
                        let first_true = matches!(&cases[0].0, Test::Con(c) if self.sigs.names[*c] == "True");
                        if !first_true { arms.swap(0, 1); }
                        C::If(scrut, arms[0].1, arms[1].1)
                    }
                    _ => C::Match(scrut, arms),
                };
                Ok(self.unit.node(out, at))
            }
        }
    }

    fn rich(&self, p: usize) -> P {
        let (pat, at) = &self.unit.src.pats[p];
        match pat {
            Pat::Wild => P::Wild(Some(*at)),
            Pat::Var(n) => P::Var(n.clone(), *at),
            Pat::Lit(Lit::Nat(n)) => P::Lit(L::Nat(*n), Some(*at)),
            Pat::Lit(Lit::Text(s)) => P::Lit(L::Text(s.clone()), Some(*at)),
            Pat::Con(n, qs) => P::Con(n.clone(), qs.iter().map(|q| self.rich(*q)).collect(), Some(*at)),
            Pat::As(n, q) => P::As(n.clone(), Box::new(self.rich(*q)), *at),
            Pat::Or(qs) => P::Or(qs.iter().map(|q| self.rich(*q)).collect(), Some(*at)),
        }
    }

    /// A surface expression as the checker's, rich forms compiled; children first, as the bootstrap does.
    fn expr(&mut self, e: usize) -> R<usize> {
        let (x, at) = self.unit.src.exprs[e].clone();
        let c = match x {
            Expr::Nat(n) => C::Nat(n),
            Expr::Text(s) => C::Text(s),
            Expr::Bool(b) => C::Bool(b),
            Expr::Unit => C::Unit,
            Expr::Var(n) => C::Var(n),
            Expr::Con(n) => C::Con(n),
            Expr::App(h, args) => {
                let h = self.expr(h)?;
                let mut out = Vec::new();
                for a in args {
                    out.push(self.expr(a)?);
                }
                C::App(h, out)
            }
            Expr::Op(o, a, b) => {
                let a = self.expr(a)?;
                C::Op(o, a, self.expr(b)?)
            }
            Expr::Lam(n, b) => C::Lam(n, self.expr(b)?),
            Expr::Let(n, v, b) => {
                let v = self.expr(v)?;
                C::Let(n, v, self.expr(b)?)
            }
            Expr::If(a, b, d) => {
                let a = self.expr(a)?;
                let b = self.expr(b)?;
                C::If(a, b, self.expr(d)?)
            }
            Expr::Seq(a, b) => {
                let a = self.expr(a)?;
                C::Seq(a, self.expr(b)?)
            }
            Expr::PLam(pats, body) => {
                let body = self.expr(body)?;
                let rich: Vec<P> = pats.iter().map(|p| self.rich(*p)).collect();
                let plan = self.rows_of(&[rich.clone()], at, "this function does", &[], None)?;
                let occs: Vec<String> = rich.iter().map(|_| self.fresh()).collect();
                let mut out = self.tree(&occs, plan, vec![(None, body)], at)?;
                for o in occs.iter().rev() {
                    out = self.unit.node(C::Lam(o.clone(), out), at);
                }
                return Ok(out);
            }
            Expr::PLet(pat, value, body) => {
                let value = self.expr(value)?;
                let body = self.expr(body)?;
                let rich = self.rich(pat);
                let plan = self.rows_of(&[vec![rich.clone()]], at, "this let does", &[], None)?;
                let occ = self.fresh();
                let tree = self.tree(&[occ.clone()], plan, vec![(None, body)], at)?;
                C::Let(occ, value, tree)
            }
            Expr::Match(scrut, arms) => {
                let scrut = self.expr(scrut)?;
                let mut done = Vec::new();
                for a in &arms {
                    let g = match a.guard {
                        Some(g) => Some(self.expr(g)?),
                        None => None,
                    };
                    done.push((self.rich(a.pat), g, self.expr(a.body)?));
                }
                let pats: Vec<Vec<P>> = done.iter().map(|(p, _, _)| vec![p.clone()]).collect();
                if flat(&done) {
                    self.rows_of(&pats, at, "this match does", &[], None)?;
                    let arms = done.into_iter().map(|(p, _, b)| (flat_pattern(&p), b)).collect();
                    C::Match(scrut, arms)
                } else {
                    let guards: Vec<bool> = done.iter().map(|(_, g, _)| g.is_some()).collect();
                    let plan = self.rows_of(&pats, at, "this match does", &guards, None)?;
                    let occ = self.fresh();
                    let rows = done.into_iter().map(|(_, guard, body)| (guard, body)).collect();
                    let tree = self.tree(&[occ.clone()], plan, rows, at)?;
                    C::Let(occ, scrut, tree)
                }
            }
        };
        Ok(self.unit.node(c, at))
    }

    /// Clauses of one name in a row become one definition with plain parameters.
    fn defs(&mut self, items: &[syntax::Def]) -> R<Vec<CDef>> {
        let mut groups: Vec<Vec<&syntax::Def>> = Vec::new();
        for d in items {
            match groups.last_mut() {
                Some(g) if g[0].name == d.name => g.push(d),
                _ => groups.push(vec![d]),
            }
        }
        let mut out = Vec::new();
        for clauses in groups {
            let d = clauses[0];
            let n = d.pats.len();
            for k in &clauses[1..] {
                if k.pats.len() != n {
                    return no(k.at, format!("every clause of {} takes {n} parameter(s)", d.name));
                }
            }
            let mut bodies = Vec::new();
            for k in &clauses {
                bodies.push(self.expr(k.body)?);
            }
            let simple = |p: &usize| matches!(self.unit.src.pats[*p].0, Pat::Var(_) | Pat::Wild);
            if clauses.len() == 1 && d.pats.iter().all(simple) {
                let params = d
                    .pats
                    .iter()
                    .map(|p| match &self.unit.src.pats[*p] {
                        (Pat::Var(v), at) => (v.clone(), *at),
                        (_, at) => (String::from("_"), *at),
                    })
                    .collect();
                out.push(CDef { name: d.name.clone(), params, body: bodies[0], at: d.at });
                continue;
            }
            let pats: Vec<Vec<P>> = clauses.iter().map(|k| k.pats.iter().map(|p| self.rich(*p)).collect()).collect();
            let what = if clauses.len() > 1 { "these clauses do" } else { "this clause does" };
            let plan = self.rows_of(&pats, d.at, what, &[], Some(&d.name))?;
            let occs: Vec<String> = (0..n).map(|_| self.fresh()).collect();
            let rows = bodies.into_iter().map(|body| (None, body)).collect();
            let body = self.tree(&occs, plan, rows, d.at)?;
            out.push(CDef { name: d.name.clone(), params: occs.into_iter().map(|o| (o, d.at)).collect(), body, at: d.at });
        }
        Ok(out)
    }
}

fn flat(arms: &[(P, Option<usize>, usize)]) -> bool {
    arms.iter().all(|(p, g, _)| {
        g.is_none()
            && match p {
                P::Var(..) | P::Wild(_) => true,
                P::Con(n, qs, _) => !["True", "False", "()"].contains(&n.as_str()) && qs.iter().all(|q| matches!(q, P::Var(..) | P::Wild(_))),
                _ => false,
            }
    })
}

fn flat_pattern(p: &P) -> FlatPat {
    match p {
        P::Wild(w) => FlatPat::Var(String::from("_"), w.unwrap()),
        P::Var(n, w) => FlatPat::Var(n.clone(), *w),
        P::Con(n, qs, w) => FlatPat::Con(
            n.clone(),
            qs.iter().map(|q| match q {
                P::Var(v, w) => (v.clone(), *w),
                other => (String::from("_"), other.at().unwrap()),
            }).collect(),
            w.unwrap(),
        ),
        _ => unreachable!(),
    }
}

/// Rewrites rich patterns in every definition and instance member: top-level definitions first, then instances.
pub fn desugar(src: syntax::Program) -> R<Unit> {
    let mut unit = Unit { src, decls: Vec::new(), core: Vec::new() };
    let decls = std::mem::take(&mut unit.src.decls);
    // the constructors are known before any pattern is compiled
    let mut early: Vec<CDecl> = Vec::new();
    for d in &decls {
        if let Decl::Data(n, ps, cs, at) = d {
            early.push(CDecl::Data(n.clone(), ps.clone(), cs.clone(), *at));
        }
    }
    let sigs = Sigs::new(&early);
    let mut m = Matrix { sigs, n: 0, unit: &mut unit };
    let mut out: Vec<CDecl> = Vec::new();
    let mut i = 0;
    while i < decls.len() {
        if let Decl::Def(d) = &decls[i] {
            let mut run = vec![d.clone()];
            while let Some(Decl::Def(next)) = decls.get(i + 1) {
                if next.name != d.name {
                    break;
                }
                run.push(next.clone());
                i += 1;
            }
            for cd in m.defs(&run)? {
                out.push(CDecl::Def(cd));
            }
        } else {
            out.push(match &decls[i] {
                Decl::Sig(n, s, at) => CDecl::Sig(n.clone(), s.clone(), *at),
                Decl::Data(n, ps, cs, at) => CDecl::Data(n.clone(), ps.clone(), cs.clone(), *at),
                Decl::Class(n, ps, sups, ms, at) => CDecl::Class(n.clone(), ps.clone(), sups.clone(), ms.clone(), *at),
                Decl::Instance(n, args, _, at) => CDecl::Instance(n.clone(), args.clone(), Vec::new(), *at),
                Decl::Def(_) => unreachable!(),
            });
        }
        i += 1;
    }
    let mut j = 0;
    for d in &decls {
        if let Decl::Instance(_, _, members, _) = d {
            while !matches!(out[j], CDecl::Instance(..)) {
                j += 1;
            }
            let ms = m.defs(members)?;
            if let CDecl::Instance(_, _, slot, _) = &mut out[j] {
                *slot = ms;
            }
            j += 1;
        }
    }
    unit.decls = out;
    unit.src.decls = decls;
    Ok(unit)
}

// ---------------------------------------------------------------- kinds

#[derive(Clone, Debug)]
enum K {
    Type,
    Arr(usize, usize),
    Var(usize),
}

// ---------------------------------------------------------------- types
//
// The bootstrap solves its unknowns with lang/compiler/inference, where a function type is the application
// (-> row a b) and a rigid variable a constant of its own. Here the same solver works on the same view, so each
// equation binds the same unknown in the same direction, and an unknown read back is rebuilt as the bootstrap
// rebuilds it: a full application of -> is a function type again.

#[derive(Clone, Debug, PartialEq)]
enum T {
    Con(String),
    App(usize, usize),
    Fun(usize, usize, usize),
    Rigid(usize),
    Meta(usize),
}

#[derive(Clone)]
struct Scheme {
    rigids: Vec<usize>,
    given: Vec<(String, Vec<usize>, At)>,
    ty: usize,
    ability: Option<String>,
}

struct ClassInfo {
    params: Vec<(String, usize)>,
    supers: Vec<String>,
    methods: Vec<(String, Scheme)>,
    rigids: Vec<usize>,
}

struct Inst {
    args: Vec<usize>,
    rigids: Vec<usize>,
    members: Vec<(CDef, Scheme)>,
    at: At,
}

#[derive(Clone)]
enum Local {
    Mono(usize),
    Poly(usize),
}

const PRIMS: [&str; 18] = [
    "ioPure", "ioBind", "ioBoth", "ioRace", "ioTimeout", "ioSleep", "ioGuarantee", "ioPrint", "ioNever", "ioStart", "ioJoin",
    "ioCancel", "ioRun", "ioPromise", "ioFill", "ioAwait", "ioShared", "ioChange",
];
const PRIM_TYPES: [&str; 4] = ["Io", "Fiber", "Promise", "Shared"];
/// Capabilities the capture pass watches: plain types here, made only by their grants.
const CAPABILITY_TYPES: [&str; 2] = ["Network", "Config"];
/// Grants, capability reads and fiber start and wait, when no definition of the name is in scope. Which
/// abilities they need (Grant, Network, Config, Fork) and what may leave a grant is the capture pass's
/// to check; this checker tracks Console only.
const CAPTURE_BUILTINS: [&str; 6] = ["withNetwork", "withConfig", "status", "setting", "fork", "await"];

/// Grants of the machine (lang/std/host/host.gh). Unlike the ones above, their abilities are tracked here, on
/// every arrow, so no use can hide in a closure, and what leaves a grant is judged by its type.
const HOST_TYPES: [&str; 1] = ["Files"];
const HOST_BUILTINS: [&str; 4] = ["withFiles", "readFile", "listFolder", "writeFile"];
/// What lent a program another program to run, until 31 December 2026. A Gaucho program starts none: the names are
/// refused where they are written, unless the program defines them itself.
const STARTS: [&str; 3] = ["withProcess", "runProgram", "runProgramAt"];
/// The abilities an arrow's row carries, in the order a written one is kept.
const TRACKED: [&str; 3] = ["Console", "Files", "Grant"];

/// Whether a program asks for the machine, and so is checked with lang/std/host/host.gh. The words count only as
/// names, not in a comment or a text.
pub fn wants_host(text: &str) -> bool {
    syntax::modules::body(text, 0).and_then(|body| syntax::lex_file(&body, 0)).is_ok_and(|toks| {
        toks.iter().any(|t| matches!(t.kind, syntax::TokKind::Name) && t.text == "withFiles")
    })
}

/// The library files a program is checked with, in order: `files` are its own files, as (path, text).
pub fn library(files: &[(String, String)]) -> Vec<&'static str> {
    let mut names = vec!["prelude.rz", "concurrent.rz"];
    if files.iter().any(|f| wants_host(&f.1)) {
        names.push("host.gh");
    }
    names
}

/// How many arguments a host primitive takes, all of which a call must give.
pub fn host_arity(name: &str) -> Option<usize> {
    Some(match name {
        "withFiles" => 1,
        "listFolder" | "writeFile" => 3,
        "readFile" => 4,
        _ => return None,
    })
}

/// An arrow's ability list names Console: the one ability a whole signature is asked about.
fn gives_console(ab: &Option<String>) -> bool {
    ab.as_deref().map_or(false, |l| l.split(", ").any(|a| a == "Console"))
}

/// Dictionary passed to a constrained name. All indices are zero-based.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Evidence {
    Instance(usize),
    Given { argument: usize, projections: Vec<usize> },
}

/// What a constrained name stands for once its dictionaries are concrete.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A top-level definition, specialised for the call's dictionaries.
    Def(String),
    /// The checked body of one instance's method.
    Method { instance: usize, member: usize },
}

/// One use of a constrained name in a body being specialised, and the dictionaries it receives.
#[derive(Clone, Debug)]
pub struct Call {
    pub node: usize,
    pub name: String,
    pub target: Target,
    pub dicts: Vec<usize>,
}

struct Wanted {
    node: usize,
    class: String,
    args: Vec<usize>,
    at: At,
    evidence: Option<Evidence>,
}

// Parent links keep even deep superclass closures linear in space.
struct Available {
    class: String,
    args: Vec<usize>,
    parent: Option<usize>,
    slot: usize,
}

pub struct Checker {
    evidence: HashMap<usize, Vec<Evidence>>,
    pub unit: Unit,
    /// Which files hold the standard library: only there may a primitive have a signature and no body.
    std_files: Vec<u16>,
    /// Which files may leave out a definition's signature (.gh): its type is then inferred.
    pub infer_files: Vec<u16>,
    unsigned: Vec<String>,
    ty: Vec<T>,
    sub: Vec<Option<usize>>,
    rigid_names: Vec<String>,
    kn: Vec<K>,
    ksub: Vec<Option<usize>>,
    arrow: usize,
    pure: usize,
    kinds: Vec<(String, usize)>,
    datas: HashMap<String, (Vec<usize>, Vec<(String, Vec<usize>)>)>,
    ctors: HashMap<String, String>,
    classes: HashMap<String, ClassInfo>,
    methods: HashMap<String, String>,
    // Keep declaration order for diagnostics. Only lookups use the index.
    instance_index: HashMap<String, HashMap<String, usize>>,
    instances: Vec<((String, String), Inst)>,
    sigs: Vec<(String, Scheme)>,
    defs: Vec<CDef>,
    exprty: Vec<Option<usize>>,
    row: usize,
    calls: Vec<(usize, usize, At)>,
    kept: Vec<(usize, At)>,
    /// The result of each host grant, its capability and where it was opened.
    lent: Vec<(usize, &'static str, At)>,
    instantiations: Vec<(usize, usize, At)>,
}

fn syn_show(src: &syntax::Program, t: usize) -> String {
    match &src.types[t].0 {
        TySyn::Con(n) | TySyn::Var(n) => n.clone(),
        TySyn::App(f, a) => {
            let s = syn_show(src, *a);
            let s = if matches!(src.types[*a].0, TySyn::Con(_) | TySyn::Var(_)) { s } else { format!("({s})") };
            format!("{} {s}", syn_show(src, *f))
        }
        TySyn::Fun(a, b, _) => format!("{} -> {}", syn_show(src, *a), syn_show(src, *b)),
    }
}

fn syn_vars(src: &syntax::Program, t: usize, out: &mut Vec<String>) {
    match &src.types[t].0 {
        TySyn::Var(n) => out.push(n.clone()),
        TySyn::Con(_) => {}
        TySyn::App(a, b) | TySyn::Fun(a, b, _) => {
            syn_vars(src, *a, out);
            syn_vars(src, *b, out);
        }
    }
}

fn mentions(src: &syntax::Program, t: usize, name: &str) -> bool {
    match &src.types[t].0 {
        TySyn::Con(n) => n == name,
        TySyn::Var(_) => false,
        TySyn::App(a, b) | TySyn::Fun(a, b, _) => mentions(src, *a, name) || mentions(src, *b, name),
    }
}

fn syn_ability(src: &syntax::Program, mut t: usize) -> Option<String> {
    let mut found = None;
    while let TySyn::Fun(_, b, ab) = &src.types[t].0 {
        if found.is_none() && gives_console(ab) {
            found = Some(String::from("Console"));
        }
        t = *b;
    }
    found
}

fn uses_local(core: &[(C, At)], e: usize, names: &[String], bound: &mut Vec<String>) -> bool {
    let free = |n: &String, bound: &Vec<String>| names.contains(n) && !bound.contains(n);
    match &core[e].0 {
        C::Var(n) => free(n, bound),
        C::App(h, args) => uses_local(core, *h, names, bound) || args.iter().any(|a| uses_local(core, *a, names, bound)),
        C::Lam(n, b) => {
            bound.push(n.clone());
            let r = uses_local(core, *b, names, bound);
            bound.pop();
            r
        }
        C::Let(n, v, b) => {
            if uses_local(core, *v, names, bound) {
                return true;
            }
            bound.push(n.clone());
            let r = uses_local(core, *b, names, bound);
            bound.pop();
            r
        }
        C::Seq(a, b) | C::Op(_, a, b) => uses_local(core, *a, names, bound) || uses_local(core, *b, names, bound),
        C::If(a, b, c) => [a, b, c].iter().any(|x| uses_local(core, **x, names, bound)),
        C::Match(s, arms) => {
            if uses_local(core, *s, names, bound) {
                return true;
            }
            arms.iter().any(|(p, body)| {
                let add: Vec<String> = match p {
                    FlatPat::Var(n, _) => vec![n.clone()],
                    FlatPat::Con(_, fs, _) => fs.iter().map(|f| f.0.clone()).collect(),
                };
                let k = bound.len();
                bound.extend(add);
                let r = uses_local(core, *body, names, bound);
                bound.truncate(k);
                r
            })
        }
        _ => false,
    }
}

impl Checker {
    pub fn new(unit: Unit, std_files: Vec<u16>) -> Checker {
        let mut c = Checker {
            unit,
            std_files,
            infer_files: Vec::new(),
            unsigned: Vec::new(),
            ty: Vec::new(),
            sub: vec![None],
            rigid_names: Vec::new(),
            kn: vec![K::Type],
            ksub: vec![None],
            arrow: 0,
            pure: 0,
            kinds: Vec::new(),
            datas: HashMap::new(),
            ctors: HashMap::new(),
            classes: HashMap::new(),
            methods: HashMap::new(),
            evidence: HashMap::new(),
            instance_index: HashMap::new(),
            instances: Vec::new(),
            sigs: Vec::new(),
            defs: Vec::new(),
            exprty: Vec::new(),
            row: 0,
            calls: Vec::new(),
            kept: Vec::new(),
            lent: Vec::new(),
            instantiations: Vec::new(),
        };
        c.arrow = c.mk(T::Con(String::from("->")));
        c.pure = c.mk(T::Con(String::from("pure")));
        c.row = c.pure;
        for name in ["Nat", "Text", "Bool", "Unit"] {
            c.kinds.push((name.to_string(), 0));
        }
        c
    }

    // ------------------------------------------------ kinds

    fn kmk(&mut self, k: K) -> usize {
        self.kn.push(k);
        self.kn.len() - 1
    }
    fn kvar(&mut self) -> usize {
        self.ksub.push(None);
        let id = self.ksub.len() - 1;
        self.kmk(K::Var(id))
    }
    fn kwalk(&self, mut k: usize) -> usize {
        while let K::Var(v) = self.kn[k] {
            match self.ksub[v] {
                Some(x) => k = x,
                None => break,
            }
        }
        k
    }
    fn kshow(&self, k: usize) -> String {
        let k = self.kwalk(k);
        if let K::Arr(a, b) = self.kn[k] {
            let s = self.kshow(a);
            if matches!(self.kn[self.kwalk(a)], K::Arr(..)) { format!("({s}) -> {}", self.kshow(b)) } else { format!("{s} -> {}", self.kshow(b)) }
        } else {
            String::from("Type")
        }
    }
    fn kequal(&self, a: usize, b: usize) -> bool {
        let (a, b) = (self.kwalk(a), self.kwalk(b));
        match (&self.kn[a], &self.kn[b]) {
            (K::Type, K::Type) => true,
            (K::Var(x), K::Var(y)) => x == y,
            (K::Arr(a1, b1), K::Arr(a2, b2)) => self.kequal(*a1, *a2) && self.kequal(*b1, *b2),
            _ => false,
        }
    }
    fn koccurs(&self, v: usize, k: usize) -> bool {
        let k = self.kwalk(k);
        match self.kn[k] {
            K::Var(x) => x == v,
            K::Arr(a, b) => self.koccurs(v, a) || self.koccurs(v, b),
            K::Type => false,
        }
    }
    fn ksolve(&mut self, a: usize, b: usize) -> bool {
        let mut trail = Vec::new();
        let mut pending = vec![(a, b)];
        let mut ok = true;
        while let Some((a, b)) = pending.pop() {
            let (mut a, mut b) = (self.kwalk(a), self.kwalk(b));
            if self.kequal(a, b) {
                continue;
            }
            if matches!(self.kn[b], K::Var(_)) {
                std::mem::swap(&mut a, &mut b);
            }
            match (self.kn[a].clone(), self.kn[b].clone()) {
                (K::Var(v), _) => {
                    if self.koccurs(v, b) {
                        ok = false;
                        break;
                    }
                    self.ksub[v] = Some(b);
                    trail.push(v);
                }
                (K::Arr(a1, b1), K::Arr(a2, b2)) => {
                    pending.push((a1, a2));
                    pending.push((b1, b2));
                }
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            for v in trail {
                self.ksub[v] = None;
            }
        }
        ok
    }
    fn kunify(&mut self, a: usize, b: usize, at: At, what: &str) -> R<()> {
        if self.ksolve(a, b) {
            return Ok(());
        }
        no(at, format!("{what} has kind {} but is used as kind {}", self.kshow(b), self.kshow(a)))
    }
    /// An unknown kind left at the end is Type.
    fn kdefault(&mut self, k: usize) -> usize {
        let k = self.kwalk(k);
        match self.kn[k] {
            K::Var(v) => {
                self.ksub[v] = Some(0);
                0
            }
            K::Arr(a, b) => {
                let a = self.kdefault(a);
                let b = self.kdefault(b);
                self.kmk(K::Arr(a, b))
            }
            K::Type => k,
        }
    }
    fn kind_syn(&mut self, k: usize) -> usize {
        match self.unit.src.kinds[k] {
            KindSyn::Type => 0,
            KindSyn::Arrow(a, b) => {
                let a = self.kind_syn(a);
                let b = self.kind_syn(b);
                self.kmk(K::Arr(a, b))
            }
        }
    }
    fn kind_named(&self, name: &str) -> Option<usize> {
        self.kinds.iter().find(|(n, _)| n == name).map(|x| x.1)
    }

    fn kind_of(&mut self, t: usize, scope: &mut Vec<(String, usize)>) -> R<usize> {
        let (syn, at) = self.unit.src.types[t].clone();
        match syn {
            TySyn::Con(n) => match self.kind_named(&n) {
                Some(k) => Ok(k),
                None => no(at, format!("unknown type {n}")),
            },
            TySyn::Var(n) => {
                if let Some((_, k)) = scope.iter().find(|(m, _)| *m == n) {
                    return Ok(*k);
                }
                let k = self.kvar();
                scope.push((n, k));
                Ok(k)
            }
            TySyn::App(f, a) => {
                let fk = self.kind_of(f, scope)?;
                let ak = self.kind_of(a, scope)?;
                let result = self.kvar();
                let arr = self.kmk(K::Arr(ak, result));
                let what = syn_show(&self.unit.src, f);
                self.kunify(arr, fk, at, &what)?;
                Ok(result)
            }
            TySyn::Fun(a, b, _) => {
                let ka = self.kind_of(a, scope)?;
                self.kunify(0, ka, at, &syn_show(&self.unit.src, a))?;
                let kb = self.kind_of(b, scope)?;
                self.kunify(0, kb, at, &syn_show(&self.unit.src, b))?;
                Ok(0)
            }
        }
    }

    // ------------------------------------------------ types

    fn mk(&mut self, t: T) -> usize {
        self.ty.push(t);
        self.ty.len() - 1
    }
    fn meta(&mut self) -> usize {
        self.sub.push(None);
        let id = self.sub.len() - 1;
        self.mk(T::Meta(id))
    }
    /// Settle an unknown for good, outside unification.
    fn sub_meta(&mut self, t: usize, to: usize) {
        if let T::Meta(m) = self.ty[t] {
            self.sub[m] = Some(to);
        }
    }
    fn con(&mut self, name: &str) -> usize {
        self.mk(T::Con(name.to_string()))
    }
    fn app(&mut self, f: usize, a: usize) -> usize {
        self.mk(T::App(f, a))
    }
    fn fun(&mut self, a: usize, b: usize, row: usize) -> usize {
        self.mk(T::Fun(a, b, row))
    }
    /// A row with one more ability in front.
    fn able(&mut self, name: &str, tail: usize) -> usize {
        let c = self.con(name);
        self.app(c, tail)
    }
    /// The two rows' first abilities differ: each tail takes the other's, over one shared rest.
    fn swap_labels(&mut self, a: usize, b: usize) -> Option<[(usize, usize); 2]> {
        let (T::App(la, ta), T::App(lb, tb)) = (self.ty[a].clone(), self.ty[b].clone()) else { return None };
        let (la, lb) = (self.walk(la), self.walk(lb));
        let (T::Con(x), T::Con(y)) = (self.ty[la].clone(), self.ty[lb].clone()) else { return None };
        if x == y || !TRACKED.contains(&x.as_str()) || !TRACKED.contains(&y.as_str()) {
            return None;
        }
        // The same open rest on both sides can never hold both.
        let end = |c: &Checker, mut t: usize| {
            loop {
                t = c.walk(t);
                match c.ty[t] {
                    T::App(_, rest) => t = rest,
                    _ => return t,
                }
            }
        };
        let (ea, eb) = (end(self, ta), end(self, tb));
        if ea == eb && matches!(self.ty[ea], T::Meta(_)) {
            return None;
        }
        let rest = self.meta();
        let (wa, wb) = (self.app(lb, rest), self.app(la, rest));
        Some([(ta, wa), (tb, wb)])
    }
    fn console(&mut self, tail: usize) -> usize {
        let c = self.con("Console");
        self.app(c, tail)
    }
    fn rigid(&mut self, name: &str) -> usize {
        self.rigid_names.push(name.to_string());
        let id = self.rigid_names.len() - 1;
        self.mk(T::Rigid(id))
    }

    /// Follow solved unknowns, without rebuilding.
    fn walk(&self, mut t: usize) -> usize {
        while let T::Meta(m) = self.ty[t] {
            match self.sub[m] {
                Some(x) => t = x,
                None => break,
            }
        }
        t
    }
    /// The solved form, rebuilt as the bootstrap reads a solution back.
    fn norm(&mut self, t: usize) -> usize {
        match self.ty[t].clone() {
            T::Meta(m) => match self.sub[m] {
                Some(x) => {
                    let r = self.norm(x);
                    self.sub[m] = Some(r);
                    r
                }
                None => t,
            },
            T::App(f, a) => {
                let (nf, na) = (self.norm(f), self.norm(a));
                if let T::App(g, x) = self.ty[nf] {
                    if let T::App(h, row) = self.ty[g] {
                        if self.ty[h] == T::Con(String::from("->")) {
                            return self.fun(x, na, row);
                        }
                    }
                }
                if nf == f && na == a { t } else { self.app(nf, na) }
            }
            T::Fun(a, b, r) => {
                let (na, nb, nr) = (self.norm(a), self.norm(b), self.norm(r));
                if na == a && nb == b && nr == r { t } else { self.fun(na, nb, nr) }
            }
            _ => t,
        }
    }
    fn prune(&mut self, t: usize) -> usize {
        if let T::Meta(m) = self.ty[t] {
            if let Some(x) = self.sub[m] {
                let r = self.norm(x);
                self.sub[m] = Some(r);
                return r;
            }
        }
        t
    }
    fn resolve(&mut self, t: usize) -> usize {
        let t = self.prune(t);
        match self.ty[t].clone() {
            T::App(f, a) => {
                let (f, a) = (self.resolve(f), self.resolve(a));
                self.app(f, a)
            }
            T::Fun(a, b, r) => {
                let (a, b, r) = (self.resolve(a), self.resolve(b), self.resolve(r));
                self.fun(a, b, r)
            }
            _ => t,
        }
    }
    /// The type as the solver sees it: head and argument, a function type as (-> row a) b.
    fn split(&mut self, t: usize) -> Option<(usize, usize)> {
        match self.ty[t] {
            T::App(f, a) => Some((f, a)),
            T::Fun(a, b, r) => {
                let h = self.app(self.arrow, r);
                let h = self.app(h, a);
                Some((h, b))
            }
            _ => None,
        }
    }
    fn atom(&self, t: usize) -> Option<String> {
        match &self.ty[t] {
            T::Con(n) => Some(n.clone()),
            T::Rigid(r) => Some(format!("%{r}")),
            _ => None,
        }
    }
    fn equal(&mut self, a: usize, b: usize) -> bool {
        let (a, b) = (self.walk(a), self.walk(b));
        if a == b {
            return true;
        }
        match (self.ty[a].clone(), self.ty[b].clone()) {
            (T::Meta(x), T::Meta(y)) => x == y,
            (T::Meta(_), _) | (_, T::Meta(_)) => false,
            _ => match (self.atom(a), self.atom(b)) {
                (Some(x), Some(y)) => x == y,
                (None, None) => {
                    let (fa, xa) = self.split(a).unwrap();
                    let (fb, xb) = self.split(b).unwrap();
                    self.equal(fa, fb) && self.equal(xa, xb)
                }
                _ => false,
            },
        }
    }
    fn occurs(&self, m: usize, t: usize) -> bool {
        let t = self.walk(t);
        match self.ty[t] {
            T::Meta(x) => x == m,
            T::App(f, a) => self.occurs(m, f) || self.occurs(m, a),
            T::Fun(a, b, r) => self.occurs(m, a) || self.occurs(m, b) || self.occurs(m, r),
            _ => false,
        }
    }
    fn solve_eq(&mut self, a: usize, b: usize) -> bool {
        let mut trail = Vec::new();
        let mut pending = vec![(a, b)];
        let mut ok = true;
        while let Some((a, b)) = pending.pop() {
            let (mut a, mut b) = (self.walk(a), self.walk(b));
            if self.equal(a, b) {
                continue;
            }
            if matches!(self.ty[b], T::Meta(_)) {
                std::mem::swap(&mut a, &mut b);
            }
            if let T::Meta(m) = self.ty[a] {
                if self.occurs(m, b) {
                    ok = false;
                    break;
                }
                self.sub[m] = Some(b);
                trail.push(m);
                continue;
            }
            if let Some(tails) = self.swap_labels(a, b) {
                pending.extend(tails);
                continue;
            }
            match (self.split(a), self.split(b)) {
                (Some((fa, xa)), Some((fb, xb))) => {
                    pending.push((fa, fb));
                    pending.push((xa, xb));
                }
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            for m in trail {
                self.sub[m] = None;
            }
        }
        ok
    }

    fn row_labels(&mut self, r: usize) -> (BTreeSet<String>, usize) {
        let mut labels = BTreeSet::new();
        let mut r = self.prune(r);
        while let T::App(f, a) = self.ty[r] {
            let f = self.prune(f);
            match &self.ty[f] {
                T::Con(n) => {
                    labels.insert(n.clone());
                    r = self.prune(a);
                }
                _ => break,
            }
        }
        (labels, r)
    }

    fn show(&mut self, t: usize, top: bool) -> String {
        let t = self.prune(t);
        match self.ty[t].clone() {
            T::Con(n) => n,
            T::Rigid(r) => self.rigid_names[r].clone(),
            T::Meta(m) => format!("?{m}"),
            T::App(f, a) => {
                let s = format!("{} {}", self.show(f, true), self.show(a, false));
                if top { s } else { format!("({s})") }
            }
            T::Fun(a, b, r) => {
                let pa = self.prune(a);
                let labels = self.row_labels(r).0;
                let arrow = if labels.is_empty() { String::from("->") } else { format!("->{{{}}}", labels.into_iter().collect::<Vec<_>>().join(", ")) };
                let sa = if matches!(self.ty[pa], T::Fun(..)) { self.show(pa, false) } else { self.show(pa, true) };
                let s = format!("{sa} {arrow} {}", self.show(b, true));
                if top { s } else { format!("({s})") }
            }
        }
    }

    fn head(&mut self, t: usize) -> usize {
        let mut t = self.prune(t);
        while let T::App(f, _) = self.ty[t] {
            t = self.prune(f);
        }
        t
    }

    fn same(&mut self, a: usize, b: usize) -> bool {
        let (a, b) = (self.prune(a), self.prune(b));
        match (self.ty[a].clone(), self.ty[b].clone()) {
            (T::Con(x), T::Con(y)) => x == y,
            (T::App(f1, a1), T::App(f2, a2)) => self.same(f1, f2) && self.same(a1, a2),
            (T::Fun(a1, b1, _), T::Fun(a2, b2, _)) => self.same(a1, a2) && self.same(b1, b2),
            (T::Meta(x), T::Meta(y)) => x == y,
            (T::Rigid(x), T::Rigid(y)) => x == y,
            _ => a == b,
        }
    }
    fn same_rigid(&mut self, a: usize, b: usize) -> bool {
        let (a, b) = (self.prune(a), self.prune(b));
        if matches!(self.ty[a], T::Rigid(_)) || matches!(self.ty[b], T::Rigid(_)) {
            return matches!((&self.ty[a], &self.ty[b]), (T::Rigid(x), T::Rigid(y)) if x == y);
        }
        if let (T::App(f1, a1), T::App(f2, a2)) = (self.ty[a].clone(), self.ty[b].clone()) {
            return self.same_rigid(f1, f2) && self.same_rigid(a1, a2);
        }
        self.same(a, b)
    }

    fn subst(&mut self, t: usize, env: &[(usize, usize)]) -> usize {
        let t = self.prune(t);
        match self.ty[t].clone() {
            T::Rigid(_) => env.iter().find(|(r, _)| self.ty[*r] == self.ty[t]).map(|x| x.1).unwrap_or(t),
            T::App(f, a) => {
                let (f, a) = (self.subst(f, env), self.subst(a, env));
                self.app(f, a)
            }
            T::Fun(a, b, r) => {
                let (a, b, r) = (self.subst(a, env), self.subst(b, env), self.subst(r, env));
                self.fun(a, b, r)
            }
            _ => t,
        }
    }

    /// t with the closed rows of its own arrows left open, for a use of a definition whose type was written.
    fn opened(&mut self, t: usize) -> usize {
        let t = self.prune(t);
        if let T::Fun(a, b, r) = self.ty[t] {
            let (labels, tail) = self.row_labels(r);
            let mut row = self.meta();
            for name in &labels {
                let c = self.con(name);
                row = self.app(c, row);
            }
            let b = self.opened(b);
            let closed = matches!(&self.ty[tail], T::Con(n) if n == "pure");
            return self.fun(a, b, if closed { row } else { r });
        }
        t
    }

    fn uses_in(&mut self, t: usize) -> BTreeSet<String> {
        let t = self.prune(t);
        match self.ty[t] {
            T::Fun(a, b, r) => {
                let mut s = self.row_labels(r).0;
                s.extend(self.uses_in(a));
                s.extend(self.uses_in(b));
                s
            }
            T::App(f, a) => {
                let mut s = self.uses_in(f);
                s.extend(self.uses_in(a));
                s
            }
            _ => BTreeSet::new(),
        }
    }

    fn occurs_bound(&mut self, m: usize, t: usize, bound: &HashMap<usize, usize>) -> bool {
        let t = match self.ty[t] {
            T::Meta(x) => bound.get(&x).copied().unwrap_or(t),
            _ => self.prune(t),
        };
        match self.ty[t] {
            T::Meta(x) => x == m,
            T::App(f, a) => self.occurs_bound(m, f, bound) || self.occurs_bound(m, a, bound),
            T::Fun(a, b, r) => self.occurs_bound(m, a, bound) || self.occurs_bound(m, b, bound) || self.occurs_bound(m, r, bound),
            _ => false,
        }
    }

    /// The equation has no solution: walk both sides as the solver did and name where they part.
    fn explain(&mut self, a: usize, b: usize, at: At, context: &str, bound: &mut HashMap<usize, usize>) -> R<()> {
        let look = |c: &Checker, t: usize, bound: &HashMap<usize, usize>| match c.ty[t] {
            T::Meta(x) => bound.get(&x).copied().unwrap_or(t),
            _ => t,
        };
        let (a, b) = (look(self, a, bound), look(self, b, bound));
        if a == b {
            return Ok(());
        }
        match (self.ty[a].clone(), self.ty[b].clone()) {
            (T::Meta(x), _) => {
                if self.occurs_bound(x, b, bound) {
                    let (sa, sb) = (self.show(a, true), self.show(b, true));
                    return no(at, format!("{context}a type would contain itself: {sa} and {sb}"));
                }
                bound.insert(x, b);
                Ok(())
            }
            (_, T::Meta(_)) => self.explain(b, a, at, context, bound),
            (T::Con(x), T::Con(y)) if x == y => Ok(()),
            (T::Rigid(x), T::Rigid(y)) if x == y => Ok(()),
            (T::App(f1, a1), T::App(f2, a2)) => {
                self.explain(f1, f2, at, context, bound)?;
                self.explain(a1, a2, at, context, bound)
            }
            (T::Fun(a1, b1, r1), T::Fun(a2, b2, r2)) => {
                self.explain(a1, a2, at, context, bound)?;
                self.explain(b1, b2, at, context, bound)?;
                let (r1, r2) = (look(self, r1, bound), look(self, r2, bound));
                let la = self.row_labels(r1).0;
                let lb = self.row_labels(r2).0;
                if la != lb {
                    let more_b: Vec<String> = lb.difference(&la).cloned().collect();
                    let (more, wanted) = if !more_b.is_empty() { (more_b, a) } else { (la.difference(&lb).cloned().collect(), b) };
                    let w = self.show(wanted, true);
                    return no(at, format!("{context}this function uses {}, but {w} does not say so", more.join(", ")));
                }
                Ok(())
            }
            (ta, tb) => {
                let meta_head = |c: &mut Checker, t: usize, is_app: bool| {
                    if !is_app {
                        return false;
                    }
                    let h = c.head(t);
                    matches!(c.ty[h], T::Meta(_))
                };
                let (aa, ba) = (matches!(ta, T::App(..)), matches!(tb, T::App(..)));
                if meta_head(self, a, aa) || meta_head(self, b, ba) {
                    let s = self.show(if aa { b } else { a }, true);
                    return no(at, format!("{context}expected a value inside a type constructor (such as Option Nat), found {s}"));
                }
                let (sa, sb) = (self.show(a, true), self.show(b, true));
                no(at, format!("{context}expected {sa}, found {sb}"))
            }
        }
    }

    fn unify(&mut self, a: usize, b: usize, at: At, context: &str) -> R<()> {
        if self.solve_eq(a, b) {
            return Ok(());
        }
        let (ra, rb) = (self.resolve(a), self.resolve(b));
        self.explain(ra, rb, at, context, &mut HashMap::new())?;
        let (sa, sb) = (self.show(a, true), self.show(b, true));
        no(at, format!("{context}expected {sa}, found {sb}"))
    }

    fn to_type(&mut self, t: usize, rigids: &[(String, usize)]) -> usize {
        match self.unit.src.types[t].0.clone() {
            TySyn::Con(n) => self.con(&n),
            TySyn::Var(n) => rigids.iter().find(|(m, _)| *m == n).unwrap().1,
            TySyn::App(f, a) => {
                let (f, a) = (self.to_type(f, rigids), self.to_type(a, rigids));
                self.app(f, a)
            }
            TySyn::Fun(a, b, ab) => {
                let (a, b) = (self.to_type(a, rigids), self.to_type(b, rigids));
                let mut row = self.pure;
                for name in TRACKED.iter().rev() {
                    if ab.as_deref().is_some_and(|l| l.split(", ").any(|a| a == *name)) {
                        row = self.able(name, row);
                    }
                }
                self.fun(a, b, row)
            }
        }
    }

    /// A written scheme: kinds first, then constraints. fixed binds class or instance variables.
    fn scheme(&mut self, s: &syntax::Scheme, at: At, fixed: &[(String, usize)], fixed_kinds: &[(String, usize)]) -> R<Scheme> {
        let mut scope: Vec<(String, usize)> = fixed_kinds.to_vec();
        for c in &s.given {
            let params = match self.classes.get(&c.class) {
                None => return no(c.at, format!("unknown class {}", c.class)),
                Some(info) => info.params.clone(),
            };
            if c.args.len() != params.len() {
                return no(c.at, format!("{} takes {} type argument(s)", c.class, params.len()));
            }
            for ((_, pk), arg) in params.iter().zip(&c.args) {
                let k = self.kind_of(*arg, &mut scope)?;
                self.kunify(*pk, k, c.at, &syn_show(&self.unit.src, *arg))?;
            }
        }
        let k = self.kind_of(s.ty, &mut scope)?;
        self.kunify(0, k, at, &syn_show(&self.unit.src, s.ty))?;
        let mut rigids: Vec<(String, usize)> = fixed.to_vec();
        for (name, k) in scope {
            if !rigids.iter().any(|(n, _)| *n == name) {
                self.kdefault(k);
                let r = self.rigid(&name);
                rigids.push((name, r));
            }
        }
        let mut given = Vec::new();
        for c in &s.given {
            let args = c.args.iter().map(|a| self.to_type(*a, &rigids)).collect();
            given.push((c.class.clone(), args, c.at));
        }
        let ty = self.to_type(s.ty, &rigids);
        let own = rigids.iter().filter(|(n, _)| fixed.is_empty() || !fixed.iter().any(|(m, _)| m == n)).map(|x| x.1).collect();
        Ok(Scheme { rigids: own, given, ty, ability: syn_ability(&self.unit.src, s.ty) })
    }

    // ------------------------------------------------ declarations

    pub fn load(&mut self) -> R<()> {
        let decls = self.unit.decls.clone();
        for d in &decls {
            if let CDecl::Data(name, _, _, at) = d {
                // The library's operations are declared over these names: a program's own type would be handed the
                // runtime's values and take them apart.
                if PRIM_TYPES.contains(&name.as_str()) && !self.std_files.contains(&at.file) {
                    return no(*at, format!("{name} is a type of the library, choose another name"));
                }
                if self.kind_named(name).is_some() {
                    return no(*at, format!("type {name} is defined twice"));
                }
                let k = self.kvar();
                self.kinds.push((name.clone(), k));
            }
        }
        for name in PRIM_TYPES {
            if self.kind_named(name).is_none() {
                let k = self.kmk(K::Arr(0, 0));
                self.kinds.push((name.to_string(), k));
            }
        }
        for name in FIXED_TYPES {
            if self.kind_named(name).is_none() {
                self.kinds.push((name.to_string(), 0));
            }
        }
        for (name, arity) in STD_TYPES {
            if self.kind_named(name).is_none() {
                let mut k = 0;
                for _ in 0..arity {
                    k = self.kmk(K::Arr(0, k));
                }
                self.kinds.push((name.to_string(), k));
            }
        }
        for name in CAPABILITY_TYPES {
            if self.kind_named(name).is_none() {
                self.kinds.push((name.to_string(), 0));
            }
        }
        if self.host() {
            for name in HOST_TYPES {
                if let Some(at) = decls.iter().find_map(|d| match d {
                    CDecl::Data(n, _, _, at) if n == name => Some(*at),
                    _ => None,
                }) {
                    return no(at, format!("{name} is lent by with{name} and by nothing else: a program cannot define it"));
                }
                self.kinds.push((name.to_string(), 0));
            }
        }
        for d in &decls {
            if let CDecl::Data(name, params, ctors, at) = d {
                self.load_data(name, params, ctors, *at)?;
            }
        }
        for d in &decls {
            if let CDecl::Class(name, params, supers, methods, at) = d {
                self.load_class(name, params, supers, methods, *at)?;
            }
        }
        let mut sigs: Vec<(String, syntax::Scheme, At)> = Vec::new();
        for d in &decls {
            match d {
                CDecl::Sig(name, s, at) => {
                    if sigs.iter().any(|x| x.0 == *name) || self.methods.contains_key(name) {
                        return no(*at, format!("{name} already has a signature"));
                    }
                    sigs.push((name.clone(), s.clone(), *at));
                }
                CDecl::Def(d) => {
                    if self.defs.iter().any(|x| x.name == d.name) {
                        return no(d.at, format!("{} is defined twice", d.name));
                    }
                    if !sigs.iter().any(|x| x.0 == d.name) && !self.infer_files.contains(&d.at.file) {
                        return no(d.at, format!("{0} needs a signature, such as {0} : Nat -> Nat", d.name));
                    }
                    self.defs.push(d.clone());
                }
                _ => {}
            }
        }
        self.unsigned = self.defs.iter().filter(|d| !sigs.iter().any(|x| x.0 == d.name)).map(|d| d.name.clone()).collect();
        for (name, s, at) in &sigs {
            let defined = self.defs.iter().any(|x| x.name == *name);
            if !defined && PRIMS.contains(&name.as_str()) && self.std_files.contains(&at.file) {
                let sc = self.scheme(s, *at, &[], &[])?;
                self.sigs.push((name.clone(), sc));
                continue;
            }
            if !defined {
                return no(*at, format!("{name} has a signature but no definition"));
            }
            let sc = self.scheme(s, *at, &[], &[])?;
            self.sigs.push((name.clone(), sc));
        }
        for d in &decls {
            if let CDecl::Instance(name, args, members, at) = d {
                self.load_instance(name, args, members, *at)?;
            }
        }
        for ((class, head), inst) in &self.instances {
            for sup in &self.classes[class].supers {
                if self.instance_id(sup, head).is_none() {
                    return no(inst.at, format!("instance {class} {head} needs an instance {sup} {head} first"));
                }
            }
        }
        Ok(())
    }

    /// Whether host.gh is among the library files, and so the host primitives are there.
    fn host(&self) -> bool {
        self.unit.decls.iter().any(|d| matches!(d, CDecl::Data(n, _, _, at) if n == "HostError" && self.std_files.contains(&at.file)))
    }

    fn load_data(&mut self, name: &str, params: &[String], ctors: &[syntax::Ctor], at: At) -> R<()> {
        let mut scope: Vec<(String, usize)> = Vec::new();
        for p in params {
            if !scope.iter().any(|(n, _)| n == p) {
                let k = self.kvar();
                scope.push((p.clone(), k));
            }
        }
        if scope.len() != params.len() {
            return no(at, format!("{name} names a parameter twice"));
        }
        for c in ctors {
            if self.ctors.contains_key(&c.name) {
                return no(c.at, format!("constructor {} is defined twice", c.name));
            }
            for f in &c.fields {
                let mut vars = Vec::new();
                syn_vars(&self.unit.src, *f, &mut vars);
                for n in vars {
                    if !scope.iter().any(|(m, _)| *m == n) {
                        return no(self.unit.src.types[*f].1, format!("type variable {n} is not a parameter of this data type"));
                    }
                }
                let k = self.kind_of(*f, &mut scope)?;
                self.kunify(0, k, c.at, &syn_show(&self.unit.src, *f))?;
            }
        }
        let mut kind = 0;
        for p in params.iter().rev() {
            let pk = scope.iter().find(|(n, _)| n == p).unwrap().1;
            let d = self.kdefault(pk);
            kind = self.kmk(K::Arr(d, kind));
        }
        let own = self.kind_named(name).unwrap();
        self.kunify(own, kind, at, name)?;
        let rigids: Vec<(String, usize)> = params.iter().map(|p| (p.clone(), self.rigid(p))).collect();
        let mut used: Vec<String> = Vec::new();
        let mut cs: Vec<(String, Vec<usize>)> = Vec::new();
        for c in ctors {
            let types: Vec<usize> = c.fields.iter().map(|f| self.to_type(*f, &rigids)).collect();
            let _recursive: Vec<bool> = c.fields.iter().map(|f| mentions(&self.unit.src, *f, name)).collect();
            match cs.iter_mut().find(|(n, _)| *n == c.name) {
                Some(slot) => slot.1 = types,
                None => cs.push((c.name.clone(), types)),
            }
            for f in &c.fields {
                syn_vars(&self.unit.src, *f, &mut used);
            }
            self.ctors.insert(c.name.clone(), name.to_string());
        }
        for p in params {
            if !used.contains(p) {
                return no(at, format!("parameter {p} of {name} is not used by any constructor"));
            }
        }
        self.datas.insert(name.to_string(), (rigids.iter().map(|x| x.1).collect(), cs));
        Ok(())
    }

    fn load_class(&mut self, name: &str, params: &[(String, usize)], supers: &[String], methods: &[syntax::Method], at: At) -> R<()> {
        if self.classes.contains_key(name) {
            return no(at, format!("class {name} is defined twice"));
        }
        let pk: Vec<(String, usize)> = params.iter().map(|(n, k)| (n.clone(), self.kind_syn(*k))).collect();
        for s in supers {
            let sk = match self.classes.get(s) {
                None => return no(at, format!("unknown superclass {s}; define it before {name}")),
                Some(sup) => sup.params[0].1,
            };
            self.kunify(sk, pk[0].1, at, &format!("superclass {s} of {name}"))?;
        }
        let fixed: Vec<(String, usize)> = pk.iter().map(|(n, _)| (n.clone(), self.rigid(n))).collect();
        let rigids: Vec<usize> = fixed.iter().map(|x| x.1).collect();
        self.classes.insert(name.to_string(), ClassInfo { params: pk.clone(), supers: supers.to_vec(), methods: Vec::new(), rigids: rigids.clone() });
        for m in methods {
            if self.methods.contains_key(&m.name) || self.classes[name].methods.iter().any(|x| x.0 == m.name) {
                return no(m.at, format!("method {} is declared twice", m.name));
            }
            let mut s = self.scheme(&m.scheme, m.at, &fixed, &pk)?;
            let mut used = Vec::new();
            syn_vars(&self.unit.src, m.scheme.ty, &mut used);
            if !used.contains(&pk[0].0) {
                return no(m.at, format!("method {} must mention {}", m.name, pk[0].0));
            }
            s.given.insert(0, (name.to_string(), rigids.clone(), m.at));
            self.classes.get_mut(name).unwrap().methods.push((m.name.clone(), s));
            self.methods.insert(m.name.clone(), name.to_string());
        }
        Ok(())
    }

    fn instance_id(&self, class: &str, head: &str) -> Option<usize> {
        self.instance_index.get(class)?.get(head).copied()
    }

    fn load_instance(&mut self, name: &str, args: &[usize], members: &[CDef], at: At) -> R<()> {
        let params = match self.classes.get(name) {
            None => return no(at, format!("unknown class {name}")),
            Some(info) => info.params.clone(),
        };
        if args.len() != params.len() {
            return no(at, format!("{name} takes {} type argument(s)", params.len()));
        }
        let mut scope: Vec<(String, usize)> = Vec::new();
        for (i, ((_, pk), arg)) in params.iter().zip(args).enumerate() {
            if i == 0 && matches!(self.unit.src.types[*arg].0, TySyn::Var(_)) {
                return no(at, format!("an instance of {name} names a type constructor, not a variable"));
            }
            let k = self.kind_of(*arg, &mut scope)?;
            self.kunify(*pk, k, at, &syn_show(&self.unit.src, *arg))?;
        }
        let mut rigids: Vec<(String, usize)> = Vec::new();
        for (n, k) in scope {
            self.kdefault(k);
            let r = self.rigid(&n);
            rigids.push((n, r));
        }
        let targs: Vec<usize> = args.iter().map(|a| self.to_type(*a, &rigids)).collect();
        let h = self.head(targs[0]);
        let hname = match &self.ty[h] {
            T::Con(n) => n.clone(),
            T::Rigid(r) => self.rigid_names[*r].clone(),
            _ => return no(at, format!("an instance of {name} names a type constructor, not a function type")),
        };
        if self.instance_id(name, &hname).is_some() {
            return no(at, format!("instance {name} {hname} is defined twice; one instance per class and type keeps every call meaning one thing"));
        }
        let (class_rigids, methods) = {
            let info = &self.classes[name];
            (info.rigids.clone(), info.methods.clone())
        };
        let env: Vec<(usize, usize)> = class_rigids.iter().copied().zip(targs.iter().copied()).collect();
        let mut out: Vec<(CDef, Scheme)> = Vec::new();
        for m in members {
            let s = match methods.iter().find(|x| x.0 == m.name) {
                None => return no(m.at, format!("{} is not a method of {name}", m.name)),
                Some(x) => x.1.clone(),
            };
            if out.iter().any(|(d, _)| d.name == m.name) {
                return no(m.at, format!("{} is defined twice in this instance", m.name));
            }
            let ty = self.subst(s.ty, &env);
            let all: Vec<usize> = rigids.iter().map(|x| x.1).chain(s.rigids.iter().copied()).collect();
            out.push((m.clone(), Scheme { rigids: all, given: s.given[1..].to_vec(), ty, ability: s.ability.clone() }));
        }
        for (mname, _) in &methods {
            if !out.iter().any(|(d, _)| d.name == *mname) {
                return no(at, format!("instance {name} {hname} is missing {mname}"));
            }
        }
        self.instance_index.entry(name.to_string()).or_default().insert(hname.clone(), self.instances.len());
        self.instances.push(((name.to_string(), hname), Inst { args: targs, rigids: rigids.iter().map(|x| x.1).collect(), members: out, at }));
        Ok(())
    }

    // ------------------------------------------------ instance resolution

    /// Given constraints closed under superclasses.
    fn entailed(&mut self, given: &[(String, Vec<usize>, At)]) -> Vec<Available> {
        let mut out = Vec::new();
        let mut todo: Vec<Available> = given.iter().enumerate().map(|(slot, (class, args, _))|
            Available { class: class.clone(), args: args.clone(), parent: None, slot }).collect();
        // solve takes the first matching dictionary. Every route to the same
        // class on this parameter has the same parents, with fresh extra
        // arguments. Keep DFS order but expand each shared ancestor once.
        let mut seen = BTreeSet::new();
        while let Some(item) = todo.pop() {
            let c = &item.class;
            let args = &item.args;
            if !seen.insert((c.clone(), args[0])) {
                continue;
            }
            let parent = Some(out.len());
            let supers = self.classes[c].supers.clone();
            for (slot, s) in supers.into_iter().enumerate() {
                let extra = self.classes[&s].params.len() - 1;
                let mut a = vec![args[0]];
                for _ in 0..extra {
                    a.push(self.meta());
                }
                todo.push(Available { class: s, args: a, parent, slot });
            }
            out.push(item);
        }
        out
    }

    /// Evidence in the order of the referenced signature's constraints.
    pub fn evidence(&self, node: usize) -> &[Evidence] {
        self.evidence.get(&node).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn instance_head(&self, id: usize) -> (&str, &str) {
        let (class, head) = &self.instances[id].0;
        (class, head)
    }

    // ------------------------------------------------ dispatch for specialisation

    pub fn instance_of(&self, class: &str, head: &str) -> Option<usize> {
        self.instance_id(class, head)
    }

    /// One instance's checked method body.
    pub fn member(&self, instance: usize, member: usize) -> &CDef {
        &self.instances[instance].1.members[member].0
    }

    fn wants(&self, t: &Target) -> Vec<(String, Vec<usize>, At)> {
        match t {
            Target::Def(name) => self.sigs.iter().find(|x| x.0 == *name).map(|x| x.1.given.clone()).unwrap_or_default(),
            Target::Method { instance, member } => self.instances[*instance].1.members[*member].1.given.clone(),
        }
    }

    fn label(&self, t: &Target) -> String {
        match t {
            Target::Def(name) => name.clone(),
            Target::Method { instance, member } => {
                let ((c, h), i) = &self.instances[*instance];
                format!("{c} {h}.{}", i.members[*member].0.name)
            }
        }
    }

    fn con_head(&mut self, t: usize) -> Option<String> {
        let h = self.head(t);
        match &self.ty[h] {
            T::Con(n) => Some(n.clone()),
            _ => None,
        }
    }

    /// A caller's dictionaries must answer the constraints in order: the same class, one type constructor for
    /// each type parameter, and the other class arguments as the instances fix them.
    fn fits(&mut self, label: &str, given: &[(String, Vec<usize>, At)], caller: &[usize]) -> Result<(), String> {
        if given.len() != caller.len() {
            return Err(format!("{label} takes {} dictionaries, given {}", given.len(), caller.len()));
        }
        for (i, (c, _, _)) in given.iter().enumerate() {
            let (dc, dh) = self.instances[caller[i]].0.clone();
            if dc != *c {
                return Err(format!("{label}: dictionary {} is {dc} {dh}, wanted {c}", i + 1));
            }
        }
        for j in 0..given.len() {
            for k in 0..given[j].1.len() {
                // What this argument must be: the head another dictionary chose for the same parameter, or a
                // constructor the signature names.
                let mut want: Option<(String, String)> = None;
                for i in 0..given.len() {
                    if (k > 0 || i < j) && self.same_rigid(given[i].1[0], given[j].1[k]) {
                        let (ic, ih) = self.instances[caller[i]].0.clone();
                        want = Some((ih.clone(), format!("{ic} {ih} fixes {ih}")));
                        break;
                    }
                }
                if want.is_none() {
                    if let Some(n) = self.con_head(given[j].1[k]) {
                        want = Some((n.clone(), format!("the signature says {n}")));
                    }
                }
                let (head, why) = match want {
                    Some(x) => x,
                    None => continue,
                };
                let (jc, jh) = self.instances[caller[j]].0.clone();
                let arg = self.instances[caller[j]].1.args[k];
                if let Some(have) = self.con_head(arg) {
                    if have != head {
                        let what = if k == 0 { jh.clone() } else { have };
                        return Err(format!("{label}: {jc} {jh} gives {what} where {why}"));
                    }
                }
            }
        }
        Ok(())
    }

    /// The concrete dictionary saved evidence stands for, given the dictionaries of the definition it sits in.
    pub fn dictionary(&self, evidence: &Evidence, given: &[(String, Vec<usize>, At)], caller: &[usize]) -> Result<usize, String> {
        match evidence {
            Evidence::Instance(id) => Ok(*id),
            Evidence::Given { argument, projections } => {
                let mut d = *caller.get(*argument).ok_or(format!("no dictionary {}", argument + 1))?;
                let mut class = given[*argument].0.clone();
                for slot in projections {
                    let head = self.instances[d].0 .1.clone();
                    let sup = self.classes[&class].supers.get(*slot).cloned().ok_or(format!("{class} has no superclass {slot}"))?;
                    d = self.instance_id(&sup, &head).ok_or(format!("no instance {sup} {head} under {class} {head}"))?;
                    class = sup;
                }
                Ok(d)
            }
        }
    }

    /// Every constrained name a definition or method body uses, with the concrete dictionaries it gets when
    /// the body is given `caller`. A method is replaced by the chosen instance's checked body.
    pub fn specialize(&mut self, target: &Target, caller: &[usize]) -> Result<Vec<Call>, String> {
        let given = self.wants(target);
        let label = self.label(target);
        self.fits(&label, &given, caller)?;
        let body = match target {
            Target::Def(name) => self.defs.iter().find(|d| d.name == *name).ok_or(format!("unknown definition {name}"))?.body,
            Target::Method { instance, member } => self.instances[*instance].1.members[*member].0.body,
        };
        let mut out = Vec::new();
        let mut pending = vec![body];
        while let Some(node) = pending.pop() {
            let expr = self.unit.core[node].0.clone();
            let saved = self.evidence(node).to_vec();
            if !saved.is_empty() {
                let name = match &expr {
                    C::Var(n) => n.clone(),
                    _ => return Err(format!("dictionary on {expr:?}")),
                };
                let name = &name;
                let mut ds = Vec::new();
                for e in &saved {
                    ds.push(self.dictionary(e, &given, caller)?);
                }
                let call = match self.methods.get(name).cloned() {
                    Some(class) => {
                        let instance = ds[0];
                        if self.instances[instance].0 .0 != class {
                            return Err(format!("{label}: {name} needs {class}, given {}", self.instances[instance].0 .0));
                        }
                        let member = self.instances[instance].1.members.iter().position(|m| m.0.name == *name).unwrap();
                        Call { node, name: name.clone(), target: Target::Method { instance, member }, dicts: ds[1..].to_vec() }
                    }
                    None => Call { node, name: name.clone(), target: Target::Def(name.clone()), dicts: ds },
                };
                out.push(call);
            }
            match expr {
                C::App(f, args) => {
                    pending.extend(args.iter().rev().copied());
                    pending.push(f);
                }
                C::Lam(_, b) => pending.push(b),
                C::Let(_, a, b) | C::Op(_, a, b) | C::Seq(a, b) => pending.extend([b, a]),
                C::If(a, b, c) => pending.extend([c, b, a]),
                C::Match(s, arms) => {
                    pending.extend(arms.iter().rev().map(|x| x.1));
                    pending.push(s);
                }
                _ => {}
            }
        }
        Ok(out)
    }

    /// Every specialisation reachable from `root` with `caller`, each once, in the order first reached.
    pub fn specializations(&mut self, root: Target, caller: Vec<usize>) -> Result<Vec<(Target, Vec<usize>)>, String> {
        let mut done: Vec<(Target, Vec<usize>)> = Vec::new();
        let mut todo = vec![(root, caller)];
        let mut at = 0;
        while at < todo.len() {
            let (t, ds) = todo[at].clone();
            at += 1;
            if done.iter().any(|x| x.0 == t && x.1 == ds) {
                continue;
            }
            for c in self.specialize(&t, &ds)? {
                todo.push((c.target, c.dicts));
            }
            done.push((t, ds));
        }
        Ok(done)
    }

    fn solve(&mut self, wanted: &mut [Wanted], given: &[(String, Vec<usize>, At)], last: bool) -> R<()> {
        let closed = self.entailed(given);
        for need in wanted {
            if need.evidence.is_some() {
                continue;
            }
            let (c, args, w) = (&need.class, &need.args, need.at);
            let h = self.head(args[0]);
            match self.ty[h].clone() {
                T::Rigid(_) => {
                    let mut found = false;
                    for (mut index, item) in closed.iter().enumerate() {
                        let (gc, gargs) = (&item.class, &item.args);
                        if gc == c && self.same_rigid(gargs[0], args[0]) {
                            for (x, y) in gargs[1..].iter().zip(&args[1..]) {
                                self.unify(*x, *y, w, "")?;
                            }
                            let mut projections = Vec::new();
                            while let Some(parent) = closed[index].parent {
                                projections.push(closed[index].slot);
                                index = parent;
                            }
                            projections.reverse();
                            need.evidence = Some(Evidence::Given { argument: closed[index].slot, projections });
                            found = true;
                            break;
                        }
                    }
                    if !found {
                        let s = self.show(args[0], true);
                        return no(w, format!("no instance {c} {s}: add {c} {s} to the signature"));
                    }
                }
                T::Con(hn) => {
                    let inst = match self.instance_id(c, &hn) {
                        None => {
                            let s = self.show(args[0], false);
                            return no(w, format!("no instance {c} {s}"));
                        }
                        Some(id) => {
                            need.evidence = Some(Evidence::Instance(id));
                            let i = &self.instances[id].1;
                            (i.rigids.clone(), i.args.clone())
                        }
                    };
                    let fresh: Vec<(usize, usize)> = inst.0.iter().map(|r| (*r, self.meta())).collect();
                    for (pattern, arg) in inst.1.iter().zip(args) {
                        let p = self.subst(*pattern, &fresh);
                        self.unify(p, *arg, w, &format!("instance {c} {hn}: "))?;
                    }
                }
                T::Meta(_) => {
                    if last {
                        return no(w, format!("ambiguous: which {c} is meant here? Give the value a type, such as (x : Option Nat), or use it where the type is known"));
                    }
                }
                _ => {
                    let s = self.show(args[0], false);
                    return no(w, format!("no instance {c} {s}"));
                }
            }
        }
        Ok(())
    }

    // Track type parameters across resolved global uses, after unification.
    // Passing a parameter through unchanged (even permuting parameters) is
    // finite. Wrapping it in a type constructor grows types only if there
    // is a path back to that parameter, possibly through other definitions.
    fn check_growth(&self) -> R<()> {
        let mut edges = vec![Vec::new(); self.rigid_names.len()];
        let mut wrapped = Vec::new();
        for &(formal, actual, at) in &self.instantiations {
            let to = match self.ty[formal] {
                T::Rigid(id) => id,
                _ => continue,
            };
            let root = self.walk(actual);
            let mut todo = vec![root];
            let mut seen = BTreeSet::new();
            while let Some(t) = todo.pop() {
                let t = self.walk(t);
                if !seen.insert(t) {
                    continue;
                }
                match self.ty[t] {
                    T::Rigid(from) => {
                        edges[from].push(to);
                        if t != root {
                            wrapped.push((from, to, at));
                        }
                    }
                    T::App(a, b) | T::Fun(a, b, _) => {
                        todo.push(a);
                        todo.push(b);
                    }
                    _ => {}
                }
            }
        }
        let mut component = vec![0usize; edges.len()];
        for (id, group) in sccs(&edges).iter().enumerate() {
            for &r in group {
                component[r] = id;
            }
        }
        for (from, to, at) in wrapped {
            if component[from] == component[to] {
                return no(at, String::from("this recursive call requires ever larger types"));
            }
        }
        Ok(())
    }

    pub fn check_all(&mut self) -> R<()> {
        self.instantiations.clear();
        self.infer_unsigned()?;
        let defs = self.defs.clone();
        for d in &defs {
            if self.unsigned.contains(&d.name) {
                continue;
            }
            let s = self.sigs.iter().find(|x| x.0 == d.name).unwrap().1.clone();
            self.check_def(d, &s, &d.name)?;
        }
        let insts: Vec<(String, String, Vec<(CDef, Scheme)>)> =
            self.instances.iter().map(|((c, h), i)| (c.clone(), h.clone(), i.members.clone())).collect();
        for (c, h, members) in insts {
            for (m, s) in members {
                self.check_def(&m, &s, &format!("{c} {h}.{}", m.name))?;
            }
        }
        self.check_growth()?;
        let main = match defs.iter().find(|d| d.name == "main") {
            None => return Err(Refused { loc: Loc::Program, message: String::from("a program needs main : Unit ->{Console} Unit") }),
            Some(d) => d.clone(),
        };
        let s = self.sigs.iter().find(|x| x.0 == "main").unwrap().1.clone();
        let mt = self.prune(s.ty);
        let ok = match self.ty[mt] {
            T::Fun(a, b, _) => {
                let unit = self.con("Unit");
                self.same(a, unit) && self.same(b, unit)
            }
            _ => false,
        };
        if !ok || !s.rigids.is_empty() {
            return no(main.at, String::from("main : Unit ->{Console} Unit or main : Unit -> Unit"));
        }
        Ok(())
    }

    /// Definitions written without a signature (.gh only) get one inferred: each group of definitions that call each
    /// other is checked together at one type each (recursion is monomorphic), in the order they are used, and what is
    /// still unknown afterwards becomes a type parameter; a row left open is closed. No class constraint is generalised.
    /// The checked program's invariants, read again after a pass has run: every node of every body
    /// typed, every name a local in scope or a known global, every constrained global carrying exactly
    /// its dictionaries (instances that exist, given slots the signature has), every constructor known,
    /// every flat match covering its type, print only at an application head and abilities only where
    /// the signature states them. A failure is the compiler's own mistake, refused with the node's place.
    pub fn verify(&self, pass: &str) -> R<()> {
        let mut bodies: Vec<(&CDef, Option<&Scheme>, String)> = Vec::new();
        for d in &self.defs {
            bodies.push((d, self.sigs.iter().find(|x| x.0 == d.name).map(|x| &x.1), d.name.clone()));
        }
        for ((c, h), i) in &self.instances {
            for (m, sc) in &i.members {
                bodies.push((m, Some(sc), format!("{c} {h}.{}", m.name)));
            }
        }
        for (d, sc, label) in bodies {
            let mut scope: Vec<String> = d.params.iter().map(|p| p.0.clone()).collect();
            self.verify_node(d.body, &mut scope, sc, &label, pass, false)?;
        }
        Ok(())
    }

    fn verify_node(&self, e: usize, scope: &mut Vec<String>, sc: Option<&Scheme>, label: &str, pass: &str, head: bool) -> R<()> {
        let (c, at) = &self.unit.core[e];
        let bad = |what: String| no(*at, format!("compiler check after {pass} failed in {label}: {what}"));
        if self.exprty.get(e).copied().flatten().is_none() {
            return bad(String::from("a node has no type"));
        }
        let local = |n: &str, scope: &Vec<String>| scope.iter().any(|x| x == n);
        let given = sc.map(|s| s.given.len()).unwrap_or(0);
        let evidence = self.evidence.get(&e).map(|v| v.as_slice()).unwrap_or(&[]);
        for ev in evidence {
            match ev {
                Evidence::Instance(i) if *i >= self.instances.len() => return bad(format!("dictionary {i} does not exist")),
                Evidence::Given { argument, .. } if *argument >= given => {
                    return bad(format!("dictionary argument {argument} is not in the signature, which has {given}"))
                }
                _ => {}
            }
        }
        match c {
            C::Var(n) if local(n, scope) => {
                if !evidence.is_empty() {
                    return bad(format!("local {n} carries dictionaries"));
                }
            }
            C::Var(n) => {
                let needs = if let Some(sig) = self.sigs.iter().find(|x| x.0 == *n).map(|x| &x.1) {
                    if sig.ability.is_some() && sig.ability != sc.and_then(|s| s.ability.clone()) {
                        return bad(format!("{n} needs the {} ability, which the signature does not give", sig.ability.clone().unwrap()));
                    }
                    sig.given.len()
                } else if let Some(cname) = self.methods.get(n) {
                    self.classes[cname].methods.iter().find(|x| x.0 == *n).unwrap().1.given.len()
                } else if n == "showNat" || CAPTURE_BUILTINS.contains(&n.as_str()) || fixed_prim(n).is_some() || std_prim(n).is_some() || (self.host() && host_arity(n).is_some()) {
                    0
                } else if n == "print" {
                    if !head {
                        return bad(String::from("print is not applied"));
                    }
                    if sc.and_then(|s| s.ability.as_deref()) != Some("Console") {
                        return bad(String::from("print runs where the signature gives no Console"));
                    }
                    0
                } else {
                    return bad(format!("unresolved name {n}"));
                };
                if evidence.len() != needs {
                    return bad(format!("{n} needs {needs} dictionaries and carries {}", evidence.len()));
                }
            }
            C::Con(n) if !self.ctors.contains_key(n) => return bad(format!("unknown constructor {n}")),
            C::Nat(_) | C::Text(_) | C::Bool(_) | C::Unit | C::Con(_) => {}
            C::App(f, args) => {
                self.verify_node(*f, scope, sc, label, pass, true)?;
                for a in args {
                    self.verify_node(*a, scope, sc, label, pass, false)?;
                }
            }
            C::Lam(n, b) => {
                scope.push(n.clone());
                self.verify_node(*b, scope, sc, label, pass, false)?;
                scope.pop();
            }
            C::Let(n, v, b) => {
                self.verify_node(*v, scope, sc, label, pass, false)?;
                scope.push(n.clone());
                self.verify_node(*b, scope, sc, label, pass, false)?;
                scope.pop();
            }
            C::Seq(a, b) | C::Op(_, a, b) => {
                self.verify_node(*a, scope, sc, label, pass, false)?;
                self.verify_node(*b, scope, sc, label, pass, false)?;
            }
            C::If(a, b, d) => {
                for x in [a, b, d] {
                    self.verify_node(*x, scope, sc, label, pass, false)?;
                }
            }
            C::Match(s, arms) => {
                self.verify_node(*s, scope, sc, label, pass, false)?;
                let mut seen: Vec<&str> = Vec::new();
                let mut data: Option<&str> = None;
                let mut total = false;
                for (p, body) in arms {
                    if total {
                        return bad(String::from("an arm after a catch-all can never run"));
                    }
                    let before = scope.len();
                    match p {
                        FlatPat::Var(n, _) => {
                            total = true;
                            scope.push(n.clone());
                        }
                        FlatPat::Con(k, fields, _) => {
                            let Some(d) = self.ctors.get(k) else { return bad(format!("unknown constructor {k}")) };
                            if data.is_some_and(|x| x != d.as_str()) {
                                return bad(format!("{k} is not a constructor of {}", data.unwrap()));
                            }
                            data = Some(d.as_str());
                            if seen.contains(&k.as_str()) {
                                return bad(format!("{k} is matched twice"));
                            }
                            seen.push(k.as_str());
                            let arity = self.datas[d].1.iter().find(|x| x.0 == *k).unwrap().1.len();
                            if fields.len() != arity {
                                return bad(format!("{k} takes {arity} fields, the arm binds {}", fields.len()));
                            }
                            scope.extend(fields.iter().map(|f| f.0.clone()));
                        }
                    }
                    self.verify_node(*body, scope, sc, label, pass, false)?;
                    scope.truncate(before);
                }
                if !total {
                    let missing = match data {
                        None => Some(String::from("a match has no arm")),
                        Some(d) => self.datas[d].1.iter().find(|x| !seen.contains(&x.0.as_str())).map(|x| format!("the match misses {}", x.0)),
                    };
                    if let Some(m) = missing {
                        return bad(m);
                    }
                }
            }
        }
        Ok(())
    }

    fn infer_unsigned(&mut self) -> R<()> {
        if self.unsigned.is_empty() {
            return Ok(());
        }
        let names = self.unsigned.clone();
        let defs: Vec<CDef> = names.iter().map(|n| self.defs.iter().find(|d| d.name == *n).unwrap().clone()).collect();
        let deps: Vec<Vec<usize>> = defs
            .iter()
            .map(|d| {
                let mut used = Vec::new();
                free_names(&self.unit.core, d.body, &mut used);
                (0..names.len()).filter(|i| used.contains(&names[*i])).collect()
            })
            .collect();
        let prints: Vec<bool> = defs
            .iter()
            .map(|d| {
                let mut used = Vec::new();
                free_names(&self.unit.core, d.body, &mut used);
                used.iter().any(|n| n == "print")
                    || used.iter().any(|n| self.sigs.iter().any(|(m, s)| m == n && s.ability.as_deref() == Some("Console")))
            })
            .collect();
        // Console is needed by a definition that prints or calls one that does.
        let mut console = prints;
        let mut changed = true;
        while changed {
            changed = false;
            for i in 0..defs.len() {
                if !console[i] && deps[i].iter().any(|j| console[*j]) {
                    console[i] = true;
                    changed = true;
                }
            }
        }
        for (i, d) in defs.iter().enumerate() {
            let mut ty = self.meta();
            if d.name == "main" && d.params.is_empty() {
                let unit = self.con("Unit");
                let row = self.meta();
                ty = self.fun(unit, unit, row);
            } else {
                for _ in &d.params {
                    let (a, row) = (self.meta(), self.meta());
                    ty = self.fun(a, ty, row);
                }
            }
            let ability = if console[i] { Some(String::from("Console")) } else { None };
            self.sigs.push((d.name.clone(), Scheme { rigids: Vec::new(), given: Vec::new(), ty, ability }));
        }
        for group in sccs(&deps) {
            for &i in &group {
                let s = self.sigs.iter().find(|x| x.0 == defs[i].name).unwrap().1.clone();
                self.check_def(&defs[i], &s, &defs[i].name)?;
            }
            for &i in &group {
                let k = self.sigs.iter().position(|x| x.0 == defs[i].name).unwrap();
                let ty = self.sigs[k].1.ty;
                let mut rigids = Vec::new();
                let ty = self.generalise(ty, &mut rigids);
                self.sigs[k].1.ty = ty;
                self.sigs[k].1.rigids = rigids;
            }
        }
        Ok(())
    }

    /// The inferred type with each row still open closed and each unknown type a parameter of its own.
    fn generalise(&mut self, t: usize, rigids: &mut Vec<usize>) -> usize {
        let t = self.prune(t);
        match self.ty[t].clone() {
            T::Meta(_) => {
                let r = self.rigid(&format!("t{}", rigids.len() + 1));
                self.sub_meta(t, r);
                rigids.push(r);
                r
            }
            T::App(f, a) => {
                let (f, a) = (self.generalise(f, rigids), self.generalise(a, rigids));
                self.app(f, a)
            }
            T::Fun(a, b, r) => {
                let tail = self.row_labels(r).1;
                if matches!(self.ty[tail], T::Meta(_)) {
                    let pure = self.pure;
                    self.sub_meta(tail, pure);
                }
                let (a, b, r) = (self.generalise(a, rigids), self.generalise(b, rigids), self.prune(r));
                self.fun(a, b, r)
            }
            _ => t,
        }
    }

    /// Each call's row must fit in the row of the function it runs in; a type a definition or constructor was used
    /// at holds no ability.
    fn abilities(&mut self) -> R<()> {
        let mut changed = true;
        while changed {
            changed = false;
            let calls = self.calls.clone();
            for (callee, caller, at) in calls {
                let need = self.row_labels(callee).0;
                let (have, mut tail) = self.row_labels(caller);
                for name in need.difference(&have).cloned().collect::<Vec<_>>() {
                    if !matches!(self.ty[tail], T::Meta(_)) {
                        return no(at, format!("this uses {name}, but the function it runs in does not say so: write ->{{{name}}} on its arrow"));
                    }
                    let c = self.con(&name);
                    let m = self.meta();
                    let lab = self.app(c, m);
                    self.unify(tail, lab, at, "")?;
                    tail = self.row_labels(caller).1;
                    changed = true;
                }
            }
        }
        for (t, cap, at) in self.lent.clone() {
            if let Some(what) = self.not_data(t, &mut Vec::new(), false) {
                let shown = self.show(t, true);
                return no(at, format!("{cap} is lent only inside with{cap}, and its result here, {shown}, could carry it out: it holds {what}"));
            }
        }
        for (t, at) in self.kept.clone() {
            let found = self.uses_in(t);
            if !found.is_empty() {
                return no(at, format!("this function uses {}, but a type parameter or a value kept in data is pure", found.into_iter().collect::<Vec<_>>().join(", ")));
            }
        }
        Ok(())
    }

    fn check_def(&mut self, d: &CDef, s: &Scheme, label: &str) -> R<()> {
        let mut ty = s.ty;
        let mut locals: HashMap<String, Local> = HashMap::new();
        self.row = self.pure;
        self.calls.clear();
        self.kept.clear();
        self.lent.clear();
        for (p, w) in &d.params {
            ty = self.prune(ty);
            let (a, b, r) = match self.ty[ty] {
                T::Fun(a, b, r) => (a, b, r),
                _ => {
                    let shown = self.show(s.ty, true);
                    return no(*w, format!("{label} takes more parameters than its type {shown} allows"));
                }
            };
            self.row = r;
            if locals.contains_key(p) {
                return no(*w, format!("parameter {p} is named twice"));
            }
            locals.insert(p.clone(), Local::Mono(a));
            ty = b;
        }
        if label == "main" && d.params.is_empty() {
            let t = self.prune(s.ty);
            match self.ty[t] {
                T::Fun(_, b, r) => {
                    self.row = r;
                    ty = b;
                }
                _ => return no(d.at, String::from("main : Unit ->{Console} Unit or main : Unit -> Unit")),
            }
        }
        let mut wanted = Vec::new();
        let mut prints = Vec::new();
        let bt = self.infer(d.body, &locals, &mut wanted, &mut prints, s)?;
        let bat = self.unit.core[d.body].1;
        self.unify(ty, bt, bat, &format!("{label}: "))?;
        // An earlier constraint may resolve only after a later one unifies
        // its arguments. Publish both passes together in signature order.
        self.solve(&mut wanted, &s.given, false)?;
        self.solve(&mut wanted, &s.given, true)?;
        for need in wanted {
            self.evidence.entry(need.node).or_default().push(need.evidence.unwrap());
        }
        self.abilities()?;
        for (node, what) in prints {
            let t = self.exprty[node].unwrap();
            let t = self.prune(t);
            let ok = matches!(&self.ty[t], T::Con(n) if n == "Nat" || n == "Text" || n == "Bool");
            if !ok && matches!(self.ty[t], T::Meta(_)) {
                return no(self.unit.core[node].1, format!("{what} Nat, Text or Bool, and the type here is not known: write a signature for {label}"));
            }
            if !ok {
                let shown = self.show(t, true);
                return no(self.unit.core[node].1, format!("{what} Nat, Text or Bool, not {shown}"));
            }
        }
        Ok(())
    }

    fn set(&mut self, e: usize, t: usize) -> usize {
        if self.exprty.len() < self.unit.core.len() {
            self.exprty.resize(self.unit.core.len(), None);
        }
        self.exprty[e] = Some(t);
        t
    }

    fn named(&mut self, name: &str) -> usize {
        self.con(name)
    }

    /// What in a type is not plain data, and could keep a capability. Data is read through its constructors' fields,
    /// each type once; there its own parameters stand for arguments looked at where they are given.
    fn not_data(&mut self, t: usize, seen: &mut Vec<String>, field: bool) -> Option<String> {
        let t = self.prune(t);
        match self.ty[t].clone() {
            T::Con(n) if HOST_TYPES.contains(&n.as_str()) || CAPABILITY_TYPES.contains(&n.as_str()) => Some(format!("the {n} capability")),
            T::Con(n) if PRIM_TYPES.contains(&n.as_str()) => Some(format!("a value of type {n}, which runs later")),
            T::Con(n) => {
                if seen.contains(&n) {
                    return None;
                }
                seen.push(n.clone());
                let fields: Vec<usize> = self.datas.get(&n).map(|d| d.1.iter().flat_map(|k| k.1.clone()).collect()).unwrap_or_default();
                fields.into_iter().find_map(|f| self.not_data(f, seen, true))
            }
            T::App(f, a) => self.not_data(f, seen, field).or_else(|| self.not_data(a, seen, field)),
            T::Fun(..) => Some(String::from("a function")),
            T::Rigid(r) if !field => Some(format!("a value of any type {}", self.rigid_names[r])),
            // Without a signature it would become a type parameter once this definition is done.
            T::Meta(_) => Some(String::from("a value whose type is not known here")),
            T::Rigid(_) => None,
        }
    }

    /// The host primitives, with the types host.gh gives. Folders are never named here: the person who starts the
    /// program does that.
    fn host_builtin(&mut self, name: &str, at: At) -> usize {
        let result = |c: &mut Checker, value: usize| {
            let (r, e) = (c.con("Result"), c.con("HostError"));
            let r = c.app(r, e);
            c.app(r, value)
        };
        if let Some(cap) = HOST_TYPES.iter().find(|t| name.strip_prefix("with") == Some(**t)) {
            let (a, rest, given) = (self.meta(), self.meta(), self.con(cap));
            self.lent.push((a, *cap, at));
            let inside = self.able(cap, rest);
            let callback = self.fun(given, a, inside);
            let outside = self.able("Grant", rest);
            let out = result(self, a);
            return self.fun(callback, out, outside);
        }
        let (args, answer): (&[&str], &str) = match name {
            "readFile" => (&["Files", "Place", "Text", "Nat"], "Text"),
            "listFolder" => (&["Files", "Place", "Text"], "Entries"),
            _ => (&["Files", "Text", "Text"], "Unit"),
        };
        let value = self.con(answer);
        let mut t = result(self, value);
        for (i, a) in args.iter().enumerate().rev() {
            let last = i + 1 == args.len();
            let rest = self.meta();
            let row = if last { self.able(args[0], rest) } else { rest };
            let a = self.con(a);
            t = self.fun(a, t, row);
        }
        t
    }

    /// withNetwork, withConfig : Text -> (Cap -> a) -> a, the callback's effects those of the call;
    /// status : Network -> Text -> Nat; setting : Config -> Text -> Nat;
    /// fork : (Unit -> a) -> Fiber a, the body's effects those of the call; await : Fiber a -> a.
    /// A fixed-width primitive's type: its arguments, then its answer, Result NumberError r when it can fail.
    fn fixed_builtin(&mut self, p: Prim) -> usize {
        let pure = self.pure;
        let mut t = self.named(p.answer);
        if p.fails {
            let (res, err) = (self.con("Result"), self.named("NumberError"));
            let re = self.app(res, err);
            t = self.app(re, t);
        }
        for a in p.args[..p.count].iter().rev() {
            let at = self.named(a);
            t = self.fun(at, t, pure);
        }
        t
    }

    /// A standard library primitive's type from its written signature: a fresh unknown per type variable,
    /// arrows to the right, application to the left, no abilities.
    fn std_builtin(&mut self, sig: &str) -> usize {
        let spaced = sig.replace('(', " ( ").replace(')', " ) ");
        let toks: Vec<&str> = spaced.split_whitespace().collect();
        let mut vars: Vec<(String, usize)> = Vec::new();
        let mut i = 0;
        let t = self.std_type(&toks, &mut i, &mut vars);
        assert!(i == toks.len(), "std primitive signature not read whole: {sig}");
        t
    }
    fn std_type(&mut self, toks: &[&str], i: &mut usize, vars: &mut Vec<(String, usize)>) -> usize {
        let mut t: Option<usize> = None;
        while *i < toks.len() && toks[*i] != ")" && toks[*i] != "->" {
            let a = if toks[*i] == "(" {
                *i += 1;
                let inner = self.std_type(toks, i, vars);
                *i += 1;
                inner
            } else {
                let w = toks[*i];
                *i += 1;
                if w.starts_with(char::is_lowercase) {
                    match vars.iter().find(|(n, _)| n == w) {
                        Some((_, m)) => *m,
                        None => {
                            let m = self.meta();
                            vars.push((w.to_string(), m));
                            m
                        }
                    }
                } else {
                    self.named(w)
                }
            };
            t = Some(match t {
                None => a,
                Some(f) => self.app(f, a),
            });
        }
        let t = t.expect("std primitive signature has an empty type");
        if *i < toks.len() && toks[*i] == "->" {
            *i += 1;
            let rest = self.std_type(toks, i, vars);
            let pure = self.pure;
            return self.fun(t, rest, pure);
        }
        t
    }

    fn capture_builtin(&mut self, name: &str) -> usize {
        let (text, pure) = (self.named("Text"), self.pure);
        match name {
            "withNetwork" | "withConfig" => {
                let cap = self.named(if name == "withNetwork" { "Network" } else { "Config" });
                let (a, r) = (self.meta(), self.meta());
                let callback = self.fun(cap, a, r);
                let rest = self.fun(callback, a, r);
                self.fun(text, rest, pure)
            }
            "status" | "setting" => {
                let cap = self.named(if name == "status" { "Network" } else { "Config" });
                let nat = self.named("Nat");
                let rest = self.fun(text, nat, pure);
                self.fun(cap, rest, pure)
            }
            "fork" => {
                let (unit, a, r) = (self.named("Unit"), self.meta(), self.meta());
                let body = self.fun(unit, a, r);
                let fiber = self.con("Fiber");
                let fa = self.app(fiber, a);
                self.fun(body, fa, r)
            }
            _ => {
                let a = self.meta();
                let fiber = self.con("Fiber");
                let fa = self.app(fiber, a);
                self.fun(fa, a, pure)
            }
        }
    }

    fn infer(&mut self, e: usize, locals: &HashMap<String, Local>, wanted: &mut Vec<Wanted>, prints: &mut Vec<(usize, &'static str)>, s: &Scheme) -> R<usize> {
        let (c, at) = self.unit.core[e].clone();
        let t = match c {
            C::Nat(_) => self.named("Nat"),
            C::Text(_) => self.named("Text"),
            C::Bool(_) => self.named("Bool"),
            C::Unit => self.named("Unit"),
            C::Var(name) => {
                if let Some(Local::Poly(pristine)) = locals.get(&name) {
                    let pristine = *pristine;
                    let used = self.unit.copy(pristine);
                    let only: HashMap<String, Local> = locals.iter().filter(|(_, v)| matches!(v, Local::Poly(_))).map(|(k, v)| (k.clone(), v.clone())).collect();
                    let t = self.infer(used, &only, wanted, prints, s)?;
                    self.unit.core[e] = self.unit.core[used].clone();
                    t
                } else if let Some(Local::Mono(t)) = locals.get(&name) {
                    *t
                } else if let Some(sig) = self.sigs.iter().find(|x| x.0 == name).map(|x| x.1.clone()) {
                    if sig.ability.is_some() && sig.ability != s.ability {
                        return no(at, format!("{name} needs the {} ability in this signature", sig.ability.unwrap()));
                    }
                    let fresh: Vec<(usize, usize)> = sig.rigids.iter().map(|r| (*r, self.meta())).collect();
                    let st = self.subst(sig.ty, &fresh);
                    let t = self.opened(st);
                    self.instantiations.extend(fresh.iter().map(|(r, m)| (*r, *m, at)));
                    self.kept.extend(fresh.iter().map(|(_, m)| (*m, at)));
                    for (c, args, _) in &sig.given {
                        let a = args.iter().map(|x| self.subst(*x, &fresh)).collect();
                        wanted.push(Wanted { node: e, class: c.clone(), args: a, at, evidence: None });
                    }
                    t
                } else if let Some(cname) = self.methods.get(&name).cloned() {
                    let (crig, m) = {
                        let cls = &self.classes[&cname];
                        (cls.rigids.clone(), cls.methods.iter().find(|x| x.0 == name).unwrap().1.clone())
                    };
                    let fresh: Vec<(usize, usize)> = crig.iter().chain(&m.rigids).map(|r| (*r, self.meta())).collect();
                    let st = self.subst(m.ty, &fresh);
                    let t = self.opened(st);
                    self.kept.extend(fresh.iter().map(|(_, x)| (*x, at)));
                    for (c, args, _) in &m.given {
                        let a = args.iter().map(|x| self.subst(*x, &fresh)).collect();
                        wanted.push(Wanted { node: e, class: c.clone(), args: a, at, evidence: None });
                    }
                    t
                } else if let Some(p) = fixed_prim(&name) {
                    self.fixed_builtin(p)
                } else if let Some(sig) = std_prim(&name) {
                    self.std_builtin(sig)
                } else if name == "showNat" {
                    let (n, tx, m) = (self.named("Nat"), self.named("Text"), self.meta());
                    self.fun(n, tx, m)
                } else if CAPTURE_BUILTINS.contains(&name.as_str()) {
                    self.capture_builtin(&name)
                } else if HOST_BUILTINS.contains(&name.as_str()) && self.host() {
                    self.host_builtin(&name, at)
                } else if name == "print" {
                    if s.ability.as_deref() != Some("Console") {
                        return no(at, String::from("print needs the Console ability: write ->{Console} in the signature"));
                    }
                    return no(at, String::from("print takes one value: print x"));
                } else {
                    // A typed hole, renamed by check_sources: a fresh unknown recorded where it stands.
                    if let Some(k) = hole_key(name.as_str()) {
                        let t = self.meta();
                        self.hole_seen(&k, t, locals, s, at);
                        t
                    } else {
                        return no(at, format!("unknown name {name}"));
                    }
                }
            }
            C::Con(name) => {
                let dname = match self.ctors.get(&name) {
                    None if HOST_TYPES.contains(&name.as_str()) => return no(at, format!("{name} has no constructor: only with{name} lends one")),
                    None => return no(at, format!("unknown constructor {name}")),
                    Some(d) => d.clone(),
                };
                let (params, cs) = self.datas[&dname].clone();
                let fields = cs.iter().find(|x| x.0 == name).unwrap().1.clone();
                let fresh: Vec<(usize, usize)> = params.iter().map(|r| (*r, self.meta())).collect();
                let mut result = self.con(&dname);
                for (_, m) in &fresh {
                    result = self.app(result, *m);
                }
                let mut ty = result;
                for f in fields.iter().rev() {
                    let ft = self.subst(*f, &fresh);
                    ty = self.fun(ft, ty, self.pure);
                }
                self.kept.extend(fresh.iter().map(|(_, m)| (*m, at)));
                ty
            }
            C::App(head, args) => {
                let is_print = matches!(&self.unit.core[head].0, C::Var(n) if n == "print") && !locals.contains_key("print");
                if is_print {
                    if s.ability.as_deref() != Some("Console") {
                        return no(at, String::from("print needs the Console ability: write ->{Console} in the signature"));
                    }
                    if args.len() != 1 {
                        return no(at, String::from("print takes one value"));
                    }
                    let at_ = self.infer(args[0], locals, wanted, prints, s)?;
                    let unit = self.named("Unit");
                    let m = self.meta();
                    let row = self.console(m);
                    let ht = self.fun(at_, unit, row);
                    self.set(head, ht);
                    self.calls.push((row, self.row, at));
                    prints.push((args[0], "print shows"));
                    let u = self.named("Unit");
                    return Ok(self.set(e, u));
                }
                let mut ty = self.infer(head, locals, wanted, prints, s)?;
                for a in args {
                    let t = self.infer(a, locals, wanted, prints, s)?;
                    let (result, row) = (self.meta(), self.meta());
                    let f = self.fun(t, result, row);
                    let aat = self.unit.core[a].1;
                    self.unify(ty, f, aat, "argument: ")?;
                    self.calls.push((row, self.row, aat));
                    ty = result;
                }
                ty
            }
            C::Lam(name, body) => {
                let (a, row, outer) = (self.meta(), self.meta(), self.row);
                let mut inner = locals.clone();
                inner.insert(name, Local::Mono(a));
                self.row = row;
                let bt = self.infer(body, &inner, wanted, prints, s)?;
                self.row = outer;
                self.fun(a, bt, row)
            }
            C::Let(name, value, body) => {
                let closed = matches!(self.unit.core[value].0, C::Lam(..))
                    && name != "_"
                    && !uses_local(&self.unit.core, value, &locals.keys().cloned().collect::<Vec<_>>(), &mut Vec::new());
                let pristine = if closed { Some(self.unit.copy(value)) } else { None };
                let vt = self.infer(value, locals, wanted, prints, s)?;
                let mut inner = locals.clone();
                // A function value that uses no local is generalised: each use is checked as its own copy of it.
                inner.insert(name, match pristine {
                    Some(p) => {
                        // With holes, a generalised local's type is kept on its pristine copy for the report.
                        if holes_on() {
                            self.set(p, vt);
                        }
                        Local::Poly(p)
                    }
                    None => Local::Mono(vt),
                });
                let start = wanted.len();
                let bt = self.infer(body, &inner, wanted, prints, s)?;
                if closed {
                    for need in &mut wanted[start..] {
                        if need.node == body {
                            need.node = e;
                        }
                    }
                    self.unit.core[e] = self.unit.core[body].clone();
                }
                bt
            }
            C::Seq(first, then) => {
                let ft = self.infer(first, locals, wanted, prints, s)?;
                let u = self.named("Unit");
                let fat = self.unit.core[first].1;
                self.unify(u, ft, fat, "a step before the last one: ")?;
                self.infer(then, locals, wanted, prints, s)?
            }
            C::If(cond, yes, no_) => {
                let ct = self.infer(cond, locals, wanted, prints, s)?;
                let b = self.named("Bool");
                let cat = self.unit.core[cond].1;
                self.unify(b, ct, cat, "condition: ")?;
                let yt = self.infer(yes, locals, wanted, prints, s)?;
                let nt = self.infer(no_, locals, wanted, prints, s)?;
                let nat = self.unit.core[no_].1;
                self.unify(yt, nt, nat, "both branches have one type: ")?;
                yt
            }
            C::Op(op, left, right) => {
                let lt = self.infer(left, locals, wanted, prints, s)?;
                let rt = self.infer(right, locals, wanted, prints, s)?;
                let (lat, rat) = (self.unit.core[left].1, self.unit.core[right].1);
                let both = |me: &mut Checker, t: &str, ctx: &str| -> R<()> {
                    let x = me.named(t);
                    me.unify(x, lt, lat, ctx)?;
                    let y = me.named(t);
                    me.unify(y, rt, rat, ctx)
                };
                match op.as_str() {
                    "+" | "-" | "*" => {
                        both(self, "Nat", &format!("{op}: "))?;
                        self.named("Nat")
                    }
                    "++" => {
                        both(self, "Text", "++: ")?;
                        self.named("Text")
                    }
                    "<" => {
                        both(self, "Nat", "<: ")?;
                        self.named("Bool")
                    }
                    _ => {
                        self.unify(lt, rt, rat, "==: ")?;
                        prints.push((left, "== compares"));
                        self.named("Bool")
                    }
                }
            }
            C::Match(scrut, arms) => {
                let st = self.infer(scrut, locals, wanted, prints, s)?;
                self.prune(st);
                let result = self.meta();
                let mut seen: Vec<String> = Vec::new();
                let mut total = false;
                let mut dname: Option<String> = None;
                for (pat, body) in &arms {
                    let mut inner = locals.clone();
                    match pat {
                        FlatPat::Var(n, w) => {
                            if total {
                                return no(*w, String::from("this arm can never be reached"));
                            }
                            total = true;
                            if n != "_" {
                                inner.insert(n.clone(), Local::Mono(st));
                            }
                        }
                        FlatPat::Con(cn, fields, w) => {
                            let dn = match self.ctors.get(cn) {
                                None => return no(*w, format!("unknown constructor {cn}")),
                                Some(d) => d.clone(),
                            };
                            if total || seen.contains(cn) {
                                return no(*w, String::from("this arm can never be reached"));
                            }
                            seen.push(cn.clone());
                            dname = Some(dn.clone());
                            let (params, cs) = self.datas[&dn].clone();
                            let ftys = cs.iter().find(|x| x.0 == *cn).unwrap().1.clone();
                            if fields.len() != ftys.len() {
                                return no(*w, format!("{cn} has {} field(s), the pattern names {}", ftys.len(), fields.len()));
                            }
                            let fresh: Vec<(usize, usize)> = params.iter().map(|r| (*r, self.meta())).collect();
                            let mut whole = self.con(&dn);
                            for (_, m) in &fresh {
                                whole = self.app(whole, *m);
                            }
                            self.unify(whole, st, *w, "pattern: ")?;
                            for ((b, _), f) in fields.iter().zip(&ftys) {
                                if b != "_" {
                                    let ft = self.subst(*f, &fresh);
                                    inner.insert(b.clone(), Local::Mono(ft));
                                }
                            }
                        }
                    }
                    let bt = self.infer(*body, &inner, wanted, prints, s)?;
                    let bat = self.unit.core[*body].1;
                    self.unify(result, bt, bat, "every arm has one type: ")?;
                }
                if !total {
                    let dn = dname.unwrap_or_default();
                    let missing: Vec<String> = self.datas.get(&dn).map(|d| d.1.iter().map(|x| x.0.clone()).filter(|c| !seen.contains(c)).collect()).unwrap_or_default();
                    if !missing.is_empty() {
                        return no(at, format!("this match does not cover {}: every case is handled, there is no default value", missing.join(", ")));
                    }
                }
                result
            }
        };
        Ok(self.set(e, t))
    }
}

/// Every name an expression mentions, bound or not; enough to order definitions.
fn free_names(core: &[(C, At)], e: usize, out: &mut Vec<String>) {
    match &core[e].0 {
        C::Var(n) => out.push(n.clone()),
        C::App(h, args) => {
            free_names(core, *h, out);
            args.iter().for_each(|a| free_names(core, *a, out));
        }
        C::Lam(_, b) => free_names(core, *b, out),
        C::Let(_, v, b) | C::Seq(v, b) | C::Op(_, v, b) => {
            free_names(core, *v, out);
            free_names(core, *b, out);
        }
        C::If(a, b, d) => {
            free_names(core, *a, out);
            free_names(core, *b, out);
            free_names(core, *d, out);
        }
        C::Match(s, arms) => {
            free_names(core, *s, out);
            arms.iter().for_each(|(_, b)| free_names(core, *b, out));
        }
        _ => {}
    }
}

/// Groups of definitions that call each other, each group after the groups it uses (Tarjan).
fn sccs(deps: &[Vec<usize>]) -> Vec<Vec<usize>> {
    struct S<'a> {
        deps: &'a [Vec<usize>],
        index: Vec<Option<usize>>,
        low: Vec<usize>,
        on: Vec<bool>,
        stack: Vec<usize>,
        next: usize,
        out: Vec<Vec<usize>>,
    }
    fn visit(s: &mut S, v: usize) {
        s.index[v] = Some(s.next);
        s.low[v] = s.next;
        s.next += 1;
        s.stack.push(v);
        s.on[v] = true;
        for &w in &s.deps[v] {
            match s.index[w] {
                None => {
                    visit(s, w);
                    s.low[v] = s.low[v].min(s.low[w]);
                }
                Some(i) if s.on[w] => s.low[v] = s.low[v].min(i),
                _ => {}
            }
        }
        if Some(s.low[v]) == s.index[v] {
            let mut group = Vec::new();
            loop {
                let w = s.stack.pop().unwrap();
                s.on[w] = false;
                group.push(w);
                if w == v {
                    break;
                }
            }
            group.sort();
            s.out.push(group);
        }
    }
    let n = deps.len();
    let mut s = S { deps, index: vec![None; n], low: vec![0; n], on: vec![false; n], stack: Vec::new(), next: 0, out: Vec::new() };
    for v in 0..n {
        if s.index[v].is_none() {
            visit(&mut s, v);
        }
    }
    s.out
}

/// The main written as a block at the margin, as in hello.rz, becomes main = with the block indented.
pub fn block_main(mut toks: Vec<syntax::Tok>) -> Vec<syntax::Tok> {
    use syntax::{Tok, TokKind};
    let text: Vec<&str> = toks.iter().map(|t| t.text.as_str()).collect();
    let block = text.len() > 1 && text[0] == "main" && text[1] == ":" && !text.windows(2).any(|w| w[0] == "main" && w[1] == "=");
    if !block {
        return toks;
    }
    let end = toks.iter().position(|t| t.kind == TokKind::Newline).unwrap() + 1;
    let at = toks[end].at;
    let new = |kind, text: &str| Tok { kind, text: text.to_string(), at };
    let last = toks.len() - 1;
    toks.insert(last, new(TokKind::Dedent, ""));
    let head = vec![new(TokKind::Name, "main"), new(TokKind::Symbol, "="), new(TokKind::Newline, ""), new(TokKind::Indent, "")];
    toks.splice(end..end, head);
    toks
}

/// Parse the files in order (the standard library first), compile their patterns and check the whole.
pub fn check_files(files: &[(String, bool)]) -> Result<Checker, (Refused, Vec<String>)> {
    let mut texts = Vec::new();
    for (path, is_std) in files {
        let text = std::fs::read_to_string(path).map_err(|e| (Refused { loc: Loc::Program, message: format!("cannot read {path}: {e}") }, files.iter().map(|f| f.0.clone()).collect::<Vec<_>>()))?;
        texts.push((path.clone(), text, *is_std));
    }
    check_sources(&texts)
}

/// The same from texts in memory: (name, text, standard library). A .gh file may leave out signatures.
pub fn check_sources(files: &[(String, String, bool)]) -> Result<Checker, (Refused, Vec<String>)> {
    check_with_report(files, |state, names| holes_message(&state.holes, &state.reports, names, state.stopped))
}

/// Let the command add suggestions without repeating inference or searching during candidate checks.
pub fn check_with_report<F>(files: &[(String, String, bool)], report: F) -> Result<Checker, (Refused, Vec<String>)>
where F: FnOnce(HoleState, &[String]) -> String {
    if let Some(state) = hole_state(files) {
        let names: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
        let first = &state.holes[0];
        let at = At { line: first.line, col: first.col, file: first.file };
        let message = syntax::modules::shown(files, &report(state, &names));
        return Err((Refused { loc: Loc::At(at), message }, names));
    }
    check_plain(files).map_err(|(r, names)| (Refused { message: syntax::modules::shown(files, &r.message), ..r }, names))
}

/// The files parsed into one program, each imported file's names its own (crate::modules); which files are
/// the standard library, and which may leave out signatures.
fn read_files(files: &[(String, String, bool)]) -> Result<(syntax::Program, Vec<u16>, Vec<u16>), Refused> {
    let placed = |r: syntax::Refusal| Refused { loc: Loc::At(r.at), message: r.message };
    let mut parser = syntax::Parser::new(Vec::new());
    let mut std_files = Vec::new();
    let mut infer_files = Vec::new();
    let mut starts = Vec::new();
    for (i, (path, text, is_std)) in files.iter().enumerate() {
        if path.ends_with(".gh") {
            infer_files.push(i as u16);
        }
        starts.push(syntax::modules::start(&parser.out));
        let toks = if *is_std {
            std_files.push(i as u16);
            syntax::lex_file(text, i as u16).map_err(placed)?
        } else {
            if let Some((s, _, message)) = syntax::safety(text) {
                return Err(Refused { loc: Loc::At(syntax::at_byte(text, s, i as u16)), message: message.to_string() });
            }
            let body = syntax::modules::body(text, i as u16).map_err(placed)?;
            let lexed = syntax::lex_file(&body, i as u16).map_err(placed)?;
            if let Some(t) = lexed.iter().find(|t| matches!(t.kind, syntax::TokKind::Name) && STARTS.contains(&t.text.as_str()) && !syntax::declares(text, &t.text)) {
                let message = format!("{} would start another program, and a Gaucho program starts no other program: what it needs is written in Gaucho", t.text);
                return Err(Refused { loc: Loc::At(t.at), message });
            }
            block_main(lexed)
        };
        parser.restart(toks);
        parser.program().map_err(placed)?;
    }
    let mut program = std::mem::take(&mut parser.out);
    syntax::modules::resolve(&mut program, files, &starts).map_err(placed)?;
    Ok((program, std_files, infer_files))
}

/// check_sources for files with no hole.
fn check_plain(files: &[(String, String, bool)]) -> Result<Checker, (Refused, Vec<String>)> {
    let names: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
    let fail = |r: Refused| (r, names.clone());
    let (program, std_files, infer_files) = read_files(files).map_err(fail)?;
    let unit = desugar(program).map_err(fail)?;
    let mut c = Checker::new(unit, std_files);
    c.infer_files = infer_files;
    c.load().map_err(fail)?;
    c.check_all().map_err(fail)?;
    c.verify("type checking").map_err(fail)?;
    Ok(c)
}

/// A refusal as the bootstrap prints it: path:line:col: message.
pub fn place(loc: Loc, files: &[String]) -> String {
    match loc {
        Loc::Program => String::from("program"),
        Loc::At(at) if at.line == 0 => format!("{}:end", files[at.file as usize]),
        Loc::At(at) => format!("{}:{}:{}", files[at.file as usize], at.line, at.col),
    }
}

/// A solved type as the checker holds it after inference: rigid variables by checker id, each arrow with
/// the ability labels of its closed row (Console is the one the checker infers).
#[derive(Clone, Debug, PartialEq)]
pub enum View {
    Con(String),
    Rigid(usize),
    App(Box<View>, Box<View>),
    Fun(Box<View>, Box<View>, Vec<String>),
}

pub struct SchemeView {
    pub given: Vec<(String, Vec<View>)>,
    pub ty: View,
    pub inferred: bool,
}

impl Checker {
    /// The scheme the checker settled for a top-level definition, written or inferred alike.
    pub fn scheme_view(&mut self, name: &str) -> Result<SchemeView, String> {
        let s = self.sigs.iter().find(|x| x.0 == name).ok_or_else(|| format!("no scheme for {name}"))?.1.clone();
        let mut given = Vec::new();
        for (class, args, _) in &s.given {
            let mut v = Vec::new();
            for &a in args {
                v.push(self.view_ty(a)?);
            }
            given.push((class.clone(), v));
        }
        let ty = self.view_ty(s.ty)?;
        Ok(SchemeView { given, ty, inferred: self.unsigned.iter().any(|n| n == name) })
    }

    /// The type the checker settled for one expression, read without changing the solution: an
    /// unknown nothing pinned down reads as Unit, since no value of it is ever made. None for a node
    /// the checker never typed (one made by a later rewrite).
    pub fn node_view(&self, e: usize) -> Option<View> {
        let t = self.exprty.get(e).copied().flatten()?;
        Some(self.loose_view(t, 0))
    }

    fn loose_view(&self, t: usize, depth: usize) -> View {
        let t = self.walk(t);
        if depth > 64 {
            return View::Con(String::from("Unit"));
        }
        match &self.ty[t] {
            T::Con(n) => View::Con(n.clone()),
            T::Rigid(r) => View::Rigid(*r),
            T::Meta(_) => View::Con(String::from("Unit")),
            T::Fun(a, b, _) => View::Fun(Box::new(self.loose_view(*a, depth + 1)), Box::new(self.loose_view(*b, depth + 1)), Vec::new()),
            T::App(f, a) => {
                // A function type is also held as ((-> row) input) output.
                if let T::App(g, x) = self.ty[self.walk(*f)] {
                    if let T::App(h, _) = self.ty[self.walk(g)] {
                        if self.ty[self.walk(h)] == T::Con(String::from("->")) {
                            return View::Fun(Box::new(self.loose_view(x, depth + 1)), Box::new(self.loose_view(*a, depth + 1)), Vec::new());
                        }
                    }
                }
                View::App(Box::new(self.loose_view(*f, depth + 1)), Box::new(self.loose_view(*a, depth + 1)))
            }
        }
    }

    fn view_ty(&mut self, t: usize) -> Result<View, String> {
        let t = self.norm(t);
        Ok(match self.ty[t].clone() {
            T::Con(n) => View::Con(n),
            T::Rigid(r) => View::Rigid(r),
            T::Meta(_) => return Err("unsolved type in a scheme".into()),
            T::App(f, a) => View::App(Box::new(self.view_ty(f)?), Box::new(self.view_ty(a)?)),
            T::Fun(a, b, r) => {
                let (labels, tail) = self.row_labels(r);
                let tail = self.prune(tail);
                if self.ty[tail] != self.ty[self.pure] {
                    return Err("open ability row in a scheme".into());
                }
                View::Fun(Box::new(self.view_ty(a)?), Box::new(self.view_ty(b)?), labels.into_iter().collect())
            }
        })
    }
}

// ---------------------------------------------------------------- typed holes
//
// A hole is `?name` or a bare `?` in an expression, outside text and comments. check_sources renames each to
// PREFIXk, with a prefix found nowhere in the sources, and checks the program; the checker meets the name as a
// fresh unknown and records where it stands (hole_seen). After checking, each unknown is read back solved as
// far as the rest of the program allowed, with the class constraints on it, the abilities its place grants,
// the locals in scope and the names that fit, ranked. The program is then refused at the first hole with the
// whole report, so a program with a hole is never verified, lowered, built or cached.

thread_local! {
    static HOLE_PREFIX: std::cell::RefCell<Option<String>> = std::cell::RefCell::new(None);
    static HOLE_GIVEN: std::cell::RefCell<Vec<(String, usize)>> = std::cell::RefCell::new(Vec::new());
    static HOLES: std::cell::RefCell<Vec<HoleSite>> = std::cell::RefCell::new(Vec::new());
}

fn holes_on() -> bool {
    HOLE_PREFIX.with(|p| p.borrow().is_some())
}

/// The hole number of a generated hole name, the prefix followed by digits only; None outside a hole check.
fn hole_key(name: &str) -> Option<String> {
    HOLE_PREFIX.with(|p| {
        let p = p.borrow();
        let pre = p.as_ref()?;
        let k = name.strip_prefix(pre.as_str())?;
        if !k.is_empty() && k.chars().all(|c| c.is_ascii_digit()) {
            Some(k.to_string())
        } else {
            None
        }
    })
}

/// One hole as written: its name (`?h`, or `?`), bytes in its file, line and column there, and how many
/// characters the renaming added on its line up to and including it.
pub struct Hole {
    pub file: u16,
    pub name: String,
    pub start: usize,
    pub end: usize,
    pub line: u32,
    pub col: u32,
    delta: i64,
}

/// Find the holes of one file, as the lexer reads lines, and the text with each renamed to PREFIXk.
pub fn find_holes(text: &str, file: u16, pre: &str, first: usize) -> (Vec<Hole>, String) {
    let (mut found, mut out) = (Vec::new(), String::new());
    let cs: Vec<(usize, char)> = text.char_indices().collect();
    let (mut i, mut line, mut col) = (0usize, 1u32, 1u32);
    let (mut in_text, mut in_comment) = (false, false);
    let mut line_delta = 0i64;
    while i < cs.len() {
        let (b, c) = cs[i];
        let next = |k: usize| cs.get(i + k).map(|x| x.1).unwrap_or('\0');
        if c == '\n' || c == '\r' {
            in_text = false;
            in_comment = false;
            line_delta = 0;
            out.push(c);
            if c == '\r' && next(1) == '\n' {
                out.push('\n');
                i += 1;
            }
            i += 1;
            line += 1;
            col = 1;
            continue;
        }
        if !in_comment && !in_text && c == '-' && next(1) == '-' && next(2) != '>' {
            in_comment = true;
        } else if !in_comment && c == '"' {
            in_text = !in_text;
        } else if in_text && c == '\\' {
            out.push(c);
            if i + 1 < cs.len() {
                out.push(next(1));
            }
            i += 2;
            col += 2;
            continue;
        } else if !in_comment && !in_text && c == '?' {
            let mut j = i + 1;
            while j < cs.len() && (cs[j].1.is_ascii_alphanumeric() || cs[j].1 == '_' || cs[j].1 == '\'') {
                j += 1;
            }
            let end = cs.get(j).map(|x| x.0).unwrap_or(text.len());
            let rewrite = format!("{pre}{}", first + found.len());
            line_delta += rewrite.chars().count() as i64 - (j - i) as i64;
            found.push(Hole { file, name: text[b..end].to_string(), start: b, end, line, col, delta: line_delta });
            out.push_str(&rewrite);
            col += (j - i) as u32;
            i = j;
            continue;
        }
        out.push(c);
        i += 1;
        col += 1;
    }
    (found, out)
}

/// A prefix found nowhere in the sources, so no renamed hole can meet the user's own names, text or comments.
fn fresh_prefix(files: &[(String, String, bool)]) -> String {
    let mut p = String::from("gauchoHole");
    while files.iter().any(|f| f.1.contains(p.as_str())) {
        p.push('Z');
    }
    p
}

/// A place in the renamed text moved back onto the text as written.
fn unrenamed(mut at: At, holes: &[Hole]) -> At {
    let mut shift = 0i64;
    for h in holes {
        if h.file == at.file && h.line == at.line && (h.col as i64 + h.delta) <= at.col as i64 {
            shift = h.delta;
        }
    }
    at.col = (at.col as i64 - shift).max(1) as u32;
    at
}

struct HoleSite {
    key: usize,
    ty: usize,
    locals: Vec<(String, Local)>,
    scheme: Scheme,
}

/// A name that fits a hole once given `more` arguments, with its type at that point.
pub struct Fit {
    pub name: String,
    pub more: usize,
    /// 0 a local, 1 the program, 2 the library.
    pub origin: u8,
    pub constraints: usize,
    pub ty: String,
    /// The ability the name calls and the hole's place does not have.
    pub refused: Option<String>,
}

pub struct HoleReport {
    pub key: usize,
    /// The expected type, unknowns lettered a, b, ... as a person writes them.
    pub ty: String,
    /// The class constraints of the hole's definition that bear on the expected type.
    pub given: Vec<String>,
    pub ability: Option<String>,
    pub locals: Vec<(String, String)>,
    pub fits: Vec<Fit>,
    /// The expected type has no unknown and no type parameter.
    pub closed: bool,
    /// The definition the hole stands in, left out of its own fits.
    pub inside: Option<String>,
}

/// Letters for unknowns, in order of appearance.
fn lettered(s: &str) -> String {
    let (mut out, mut seen): (String, Vec<String>) = (String::new(), Vec::new());
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '?' && i + 1 < cs.len() && cs[i + 1].is_ascii_digit() {
            let mut j = i + 1;
            while j < cs.len() && cs[j].is_ascii_digit() {
                j += 1;
            }
            let id: String = cs[i + 1..j].iter().collect();
            let n = match seen.iter().position(|x| *x == id) {
                Some(n) => n,
                None => {
                    seen.push(id);
                    seen.len() - 1
                }
            };
            out.push((b'a' + (n % 26) as u8) as char);
            if n >= 26 {
                out.push_str(&(n / 26).to_string());
            }
            i = j;
        } else {
            out.push(cs[i]);
            i += 1;
        }
    }
    out
}

fn padded(s: &str, width: usize) -> String {
    let mut out = s.to_string();
    while out.chars().count() < width {
        out.push(' ');
    }
    out
}

impl Checker {
    fn hole_seen(&mut self, key: &str, t: usize, locals: &HashMap<String, Local>, s: &Scheme, _at: At) {
        let key: usize = key.parse().unwrap_or(usize::MAX);
        let mut ls: Vec<(String, Local)> = locals.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        ls.sort_by(|a, b| a.0.cmp(&b.0));
        let scheme = s.clone();
        HOLES.with(|h| {
            let mut h = h.borrow_mut();
            // A let-bound value is checked again at each use: keep the first sighting.
            if !h.iter().any(|x| x.key == key) {
                h.push(HoleSite { key, ty: t, locals: ls, scheme });
            }
        });
    }

    /// Whether a type still has an unknown, a type parameter (collected in rigids) or an open ability row.
    fn mentions_free(&mut self, t: usize, rigids: &mut BTreeSet<usize>) -> bool {
        let t = self.prune(t);
        match self.ty[t].clone() {
            T::Meta(_) => true,
            T::Rigid(r) => {
                rigids.insert(r);
                true
            }
            T::Con(_) => false,
            T::App(f, a) => {
                let x = self.mentions_free(f, rigids);
                self.mentions_free(a, rigids) || x
            }
            T::Fun(a, b, r) => {
                let x = self.mentions_free(a, rigids);
                let y = self.mentions_free(b, rigids);
                let (_, tail) = self.row_labels(r);
                let open = !matches!(&self.ty[tail], T::Con(n) if n == "pure");
                x || y || (open && !matches!(self.ty[tail], T::Meta(_)))
            }
        }
    }

    fn in_library(&self, name: &str) -> bool {
        match self.defs.iter().find(|d| d.name == name) {
            Some(d) => self.std_files.contains(&d.at.file),
            None => true,
        }
    }

    fn arrow_applied(&mut self, t: usize) -> bool {
        let t = self.prune(t);
        match self.ty[t] {
            T::App(f, a) => self.head(t) == self.arrow || self.arrow_applied(f) || self.arrow_applied(a),
            T::Fun(a, b, _) => self.arrow_applied(a) || self.arrow_applied(b),
            _ => false,
        }
    }

    /// After unifying: no function type taken for a type constructor, and every constraint whose type is known
    /// has an instance (or, on a type parameter, is given by the hole's own signature).
    fn coherent(&mut self, whole: usize, wants: &[(String, Vec<usize>)]) -> bool {
        if self.arrow_applied(whole) {
            return false;
        }
        for (class, args) in wants {
            if let Some(a) = args.first() {
                if self.arrow_applied(*a) {
                    return false;
                }
                if let Some(h) = self.con_head(*a) {
                    if self.instance_of(class, &h).is_none() {
                        return false;
                    }
                }
                let h = self.head(*a);
                // A partial fit can solve the class parameter to the hole's
                // entire arrow. Instance declarations forbid function heads.
                if let T::Fun(_, _, _) = self.ty[h] {
                    return false;
                }
                if let T::Rigid(r) = self.ty[h] {
                    let given = HOLE_GIVEN.with(|g| g.borrow().clone());
                    if !given.iter().any(|(g, gr)| *gr == r && self.below(g, class)) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Whether a given constraint of class g also gives class c (c is g or one of its superclasses).
    fn below(&self, g: &str, c: &str) -> bool {
        let mut todo = vec![g.to_string()];
        let mut seen = BTreeSet::new();
        while let Some(x) = todo.pop() {
            if x == c {
                return true;
            }
            if seen.insert(x.clone()) {
                if let Some(info) = self.classes.get(&x) {
                    todo.extend(info.supers.iter().cloned());
                }
            }
        }
        false
    }

    /// Try one candidate (its instantiated type and constraints): with 0 to 3 more arguments, the first count
    /// after which it unifies with the hole is its fit. Every trial is undone.
    fn try_fit(&mut self, hole: usize, whole: usize, wants: &[(String, Vec<usize>)], mark: (usize, Vec<Option<usize>>, usize)) -> Option<(usize, String)> {
        let (tl, sl, rl) = mark;
        let mut cur = whole;
        let mut found = None;
        for more in 0..=3 {
            let sub = self.sub.clone();
            let c = self.prune(cur);
            if self.solve_eq(c, hole) && self.coherent(whole, wants) {
                let shown = self.show(whole, true);
                found = Some((more, lettered(&shown)));
            }
            self.sub = sub;
            if found.is_some() {
                break;
            }
            match self.ty[c] {
                T::Fun(_, b, _) => cur = b,
                _ => break,
            }
        }
        self.ty.truncate(tl);
        self.sub = sl;
        self.rigid_names.truncate(rl);
        found
    }

    fn hole_reports(&mut self) -> Vec<HoleReport> {
        let sites: Vec<HoleSite> = HOLES.with(|h| std::mem::take(&mut *h.borrow_mut()));
        let mut out = Vec::new();
        for site in sites {
            let hole = self.prune(site.ty);
            let shown = self.show(hole, true);
            let mut rigids = BTreeSet::new();
            let free = self.mentions_free(hole, &mut rigids);
            let mut given = Vec::new();
            let mut hg = Vec::new();
            for (class, args, _) in &site.scheme.given {
                let mut rs = BTreeSet::new();
                for a in args {
                    self.mentions_free(*a, &mut rs);
                }
                if rs.iter().any(|r| rigids.contains(r)) {
                    let shown: Vec<String> = args.iter().map(|a| self.show(*a, false)).collect();
                    given.push(format!("{class} {}", shown.join(" ")));
                }
                if let Some(a) = args.first() {
                    let h = self.head(*a);
                    if let T::Rigid(r) = self.ty[h] {
                        hg.push((class.clone(), r));
                    }
                }
            }
            HOLE_GIVEN.with(|g| *g.borrow_mut() = hg);
            let inside = self.sigs.iter().find(|x| x.1.ty == site.scheme.ty).map(|x| x.0.clone());
            let mut locals = Vec::new();
            let mut fits = Vec::new();
            for (name, l) in &site.locals {
                let t = match l {
                    Local::Mono(t) => Some(*t),
                    Local::Poly(node) => self.exprty.get(*node).copied().flatten(),
                };
                let Some(t) = t else {
                    locals.push((name.clone(), String::from("(not yet known)")));
                    continue;
                };
                let s = self.show(t, true);
                locals.push((name.clone(), lettered(&s)));
                let mark = (self.ty.len(), self.sub.clone(), self.rigid_names.len());
                if let Some((more, ty)) = self.try_fit(hole, t, &[], mark) {
                    fits.push(Fit { name: name.clone(), more, origin: 0, constraints: 0, ty, refused: None });
                }
            }
            let shadowed = |n: &str| site.locals.iter().any(|(l, _)| l == n);
            let pre = HOLE_PREFIX.with(|p| p.borrow().clone()).unwrap_or_default();
            let sigs = self.sigs.clone();
            for (name, sig) in &sigs {
                if name == "main" || name.starts_with(pre.as_str()) || Some(name) == inside.as_ref() || shadowed(name) {
                    continue;
                }
                let mark = (self.ty.len(), self.sub.clone(), self.rigid_names.len());
                let fresh: Vec<(usize, usize)> = sig.rigids.iter().map(|r| (*r, self.meta())).collect();
                let st = self.subst(sig.ty, &fresh);
                let wants: Vec<(String, Vec<usize>)> = sig.given.iter().map(|(k, a, _)| (k.clone(), a.iter().map(|x| self.subst(*x, &fresh)).collect())).collect();
                let whole = self.opened(st);
                if let Some((more, ty)) = self.try_fit(hole, whole, &wants, mark) {
                    let refused = match &sig.ability {
                        Some(a) if sig.ability != site.scheme.ability => Some(a.clone()),
                        _ => None,
                    };
                    let origin = if self.in_library(name) { 2 } else { 1 };
                    fits.push(Fit { name: name.clone(), more, origin, constraints: sig.given.len(), ty, refused });
                }
            }
            let mut methods: Vec<(String, String)> = self.methods.iter().map(|(m, c)| (m.clone(), c.clone())).collect();
            methods.sort();
            for (name, cname) in methods {
                if shadowed(&name) {
                    continue;
                }
                let (crig, m) = {
                    let cls = &self.classes[&cname];
                    (cls.rigids.clone(), cls.methods.iter().find(|x| x.0 == name).unwrap().1.clone())
                };
                let mark = (self.ty.len(), self.sub.clone(), self.rigid_names.len());
                let mut fresh: Vec<(usize, usize)> = Vec::new();
                for r in crig.iter().chain(&m.rigids) {
                    let v = self.meta();
                    fresh.push((*r, v));
                }
                let st = self.subst(m.ty, &fresh);
                let mut wants: Vec<(String, Vec<usize>)> = m.given.iter().map(|(k, a, _)| (k.clone(), a.iter().map(|x| self.subst(*x, &fresh)).collect())).collect();
                // The class's own constraint, on its parameters.
                let own: Vec<usize> = crig.iter().map(|r| fresh.iter().find(|x| x.0 == *r).unwrap().1).collect();
                wants.push((cname.clone(), own));
                let whole = self.opened(st);
                if let Some((more, ty)) = self.try_fit(hole, whole, &wants, mark) {
                    fits.push(Fit { name, more, origin: 2, constraints: 1 + m.given.len(), ty, refused: None });
                }
            }
            if !shadowed("showNat") {
                let mark = (self.ty.len(), self.sub.clone(), self.rigid_names.len());
                let (n, tx, m) = (self.named("Nat"), self.named("Text"), self.meta());
                let whole = self.fun(n, tx, m);
                if let Some((more, ty)) = self.try_fit(hole, whole, &[], mark) {
                    fits.push(Fit { name: String::from("showNat"), more, origin: 2, constraints: 0, ty, refused: None });
                }
            }
            fits.sort_by(|a, b| (a.refused.is_some(), a.more, a.origin, a.constraints, &a.name).cmp(&(b.refused.is_some(), b.more, b.origin, b.constraints, &b.name)));
            out.push(HoleReport { key: site.key, ty: lettered(&shown), given, ability: site.scheme.ability.clone(), locals, fits, closed: !free, inside });
        }
        out
    }
}

/// The report of every hole, as rattle check prints it under the first hole's place.
pub fn holes_message(holes: &[Hole], reports: &[HoleReport], names: &[String], stopped: Option<String>) -> String {
    let mut m = format!("{} hole{} to fill; a program with a hole is not built", holes.len(), if holes.len() == 1 { "" } else { "s" });
    for (k, h) in holes.iter().enumerate() {
        let file = &names[h.file as usize];
        let Some(r) = reports.iter().find(|r| r.key == k) else {
            m.push_str(&format!("\n{file}:{}:{}: {} not reached: checking stopped first", h.line, h.col, h.name));
            continue;
        };
        let given = if r.given.is_empty() { String::new() } else { format!("{} => ", r.given.join(", ")) };
        m.push_str(&format!("\n{file}:{}:{}: {} : {given}{}", h.line, h.col, h.name, r.ty));
        m.push_str(&format!("\n  bytes      {}..{}", h.start, h.end));
        let ability = match &r.ability {
            Some(a) => format!("{{{a}}}"),
            None => String::from("none"),
        };
        m.push_str(&format!("\n  abilities  {ability}"));
        if let Some(d) = &r.inside {
            m.push_str(&format!("\n  inside     {d}"));
        }
        for (n, t) in &r.locals {
            m.push_str(&format!("\n  local      {n} : {t}"));
        }
        for f in &r.fits {
            let more = if f.more == 0 { String::from("exact") } else { format!("needs {} more", f.more) };
            let origin = ["local", "here", "library"][f.origin as usize];
            match &f.refused {
                None => m.push_str(&format!("\n  fits  {} {}  {}  ({})", padded(&f.name, 9), padded(&more, 12), padded(origin, 7), f.ty)),
                Some(a) => m.push_str(&format!("\n  refused {} {}  {}  needs the {a} ability here", padded(&f.name, 7), padded(&more, 12), padded(origin, 7))),
            }
        }
        if !r.closed {
            m.push_str("\n  (the expected type still has unknowns or type parameters)");
        }
    }
    if let Some(s) = stopped {
        m.push_str(&format!("\n{s}"));
    }
    m
}

/// check_plain up to checking, keeping the checker whether or not checking refused, so every hole reached is
/// reported beside the refusal that stopped the rest.
fn check_kept(files: &[(String, String, bool)]) -> (Option<Checker>, Option<Refused>) {
    HOLES.with(|h| h.borrow_mut().clear());
    let (program, std_files, infer_files) = match read_files(files) {
        Ok(read) => read,
        Err(r) => return (None, Some(r)),
    };
    let unit = match desugar(program) {
        Ok(u) => u,
        Err(r) => return (None, Some(r)),
    };
    let mut c = Checker::new(unit, std_files);
    c.infer_files = infer_files;
    if let Err(r) = c.load() {
        return (Some(c), Some(r));
    }
    let r = c.check_all().err();
    (Some(c), r)
}

// ---------------------------------------------------------------- hole state for the fill search
//
/// Inference shared by ordinary refusals, command-line suggestions and editor requests.
pub struct HoleState {
    pub prefix: String,
    pub holes: Vec<Hole>,
    pub renamed: Vec<(String, String, bool)>,
    pub reports: Vec<HoleReport>,
    /// The refusal that stopped checking, placed on the text as written.
    pub stopped: Option<String>,
}

/// None when no source outside the library holds a hole.
pub fn hole_state(files: &[(String, String, bool)]) -> Option<HoleState> {
    let pre = fresh_prefix(files);
    let mut holes = Vec::new();
    let mut renamed = Vec::new();
    for (i, (path, text, is_std)) in files.iter().enumerate() {
        if *is_std {
            renamed.push((path.clone(), text.clone(), true));
            continue;
        }
        let (found, out) = find_holes(text, i as u16, &pre, holes.len());
        holes.extend(found);
        renamed.push((path.clone(), out, false));
    }
    if holes.is_empty() {
        return None;
    }
    let names: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
    HOLE_PREFIX.with(|p| *p.borrow_mut() = Some(pre.clone()));
    let (mut checker, refused) = check_kept(&renamed);
    let reports = match &mut checker {
        Some(c) => c.hole_reports(),
        None => Vec::new(),
    };
    HOLE_PREFIX.with(|p| *p.borrow_mut() = None);
    HOLES.with(|h| h.borrow_mut().clear());
    let stopped = refused.map(|r| {
        let loc = match r.loc {
            Loc::At(at) => Loc::At(unrenamed(at, &holes)),
            other => other,
        };
        format!("{}: {}", place(loc, &names), r.message)
    });
    Some(HoleState { prefix: pre, holes, renamed, reports, stopped })
}


/// U8, U32, U64 and I64, known to the checker as Nat and Text are.
const FIXED_TYPES: [&str; 4] = ["U8", "U32", "U64", "I64"];

#[derive(Clone, Copy)]
struct Prim {
    args: [&'static str; 2],
    count: usize,
    answer: &'static str,
    fails: bool,
}
impl Prim {
    fn new(args: &[&'static str], answer: &'static str, fails: bool) -> Prim {
        let mut a = [""; 2];
        a[..args.len()].copy_from_slice(args);
        Prim { args: a, count: args.len(), answer, fails }
    }
}

/// The primitive called NAME: a width prefix (u8, u32, u64, i64) and one of 22 operations, 88 in all.
fn fixed_prim(name: &str) -> Option<Prim> {
    let (t, op) = [("u8", "U8"), ("u32", "U32"), ("u64", "U64"), ("i64", "I64")]
        .iter()
        .find_map(|(p, t)| name.strip_prefix(p).filter(|op| op.starts_with(char::is_uppercase)).map(|op| (*t, op)))?;
    let p = match op {
        "CheckedAdd" | "CheckedSub" | "CheckedMul" | "Divide" | "Remainder" => Prim::new(&[t, t], t, true),
        "WrappingAdd" | "WrappingSub" | "WrappingMul" | "BitAnd" | "BitOr" | "BitXor" => Prim::new(&[t, t], t, false),
        "ShiftLeft" | "ShiftRight" => Prim::new(&[t, "Nat"], t, true),
        "Less" | "Same" => Prim::new(&[t, t], "Bool", false),
        "ToU8" => Prim::new(&[t], "U8", true),
        "ToU32" => Prim::new(&[t], "U32", true),
        "ToU64" => Prim::new(&[t], "U64", true),
        "ToI64" => Prim::new(&[t], "I64", true),
        "ToNat" => Prim::new(&[t], "Nat", true),
        "FromNat" => Prim::new(&["Nat"], t, true),
        "ShowFixed" => Prim::new(&[t], "Text", false),
        _ => return None,
    };
    Some(p)
}

/// Every primitive name, for the count the check prints.
pub fn fixed_prim_names() -> Vec<String> {
    let ops = ["CheckedAdd", "CheckedSub", "CheckedMul", "WrappingAdd", "WrappingSub", "WrappingMul", "Divide",
        "Remainder", "BitAnd", "BitOr", "BitXor", "ShiftLeft", "ShiftRight", "Less", "Same", "ToU8", "ToU32",
        "ToU64", "ToI64", "ToNat", "FromNat", "ShowFixed"];
    let mut v = Vec::new();
    for p in ["u8", "u32", "u64", "i64"] {
        for o in ops {
            let n = format!("{p}{o}");
            if fixed_prim(&n).is_some() {
                v.push(n);
            }
        }
    }
    v
}

/// Bytes, Array, Map and Set with the number of type parameters each takes.
const STD_TYPES: [(&str, usize); 4] = [("Bytes", 0), ("Array", 1), ("Set", 1), ("Map", 2)];

/// The bytes and text primitives lang/std/text/text.gh names (and bytesOne, which builds Bytes from one U8), and
/// the array, map and set operations of lang/std/collections/mod.rs under the names tools/gaucho-std-wired uses.
/// Order and TextError are text.gh's own data types.
const STD_PRIMS: &[(&str, &str)] = &[
    ("bytesOne", "U8 -> Bytes"),
    ("bytesLength", "Bytes -> Nat"),
    ("bytesAt", "Bytes -> Nat -> Option U8"),
    ("bytesSlice", "Bytes -> Nat -> Nat -> Option Bytes"),
    ("bytesConcat", "Bytes -> Bytes -> Bytes"),
    ("bytesCompare", "Bytes -> Bytes -> Order"),
    ("textFromBytes", "Bytes -> Result TextError Text"),
    ("textBytes", "Text -> Bytes"),
    ("textLength", "Text -> Nat"),
    ("textByteLength", "Text -> Nat"),
    ("textSlice", "Text -> Nat -> Nat -> Option Text"),
    ("textConcat", "Text -> Text -> Text"),
    ("textCompare", "Text -> Text -> Order"),
    ("arrayEmpty", "Array a"),
    ("arrayLength", "Array a -> Nat"),
    ("arrayAt", "Array a -> Nat -> Option a"),
    ("arrayPush", "Array a -> a -> Array a"),
    ("arraySet", "Array a -> Nat -> a -> Option (Array a)"),
    ("arraySlice", "Array a -> Nat -> Nat -> Option (Array a)"),
    ("arrayDistinct", "Array a -> Array a"),
    ("mapEmpty", "Map k v"),
    ("mapLength", "Map k v -> Nat"),
    ("mapGet", "Map k v -> k -> Option v"),
    ("mapPut", "Map k v -> k -> v -> Map k v"),
    ("mapCut", "Map k v -> k -> Map k v"),
    ("mapKeys", "Map k v -> Array k"),
    ("setEmpty", "Set k"),
    ("setLength", "Set k -> Nat"),
    ("setHas", "Set k -> k -> Bool"),
    ("setPut", "Set k -> k -> Set k"),
    ("setCut", "Set k -> k -> Set k"),
    ("setKeys", "Set k -> Array k"),
    ("setUnion", "Set k -> Set k -> Set k"),
    ("setBoth", "Set k -> Set k -> Set k"),
    ("setMinus", "Set k -> Set k -> Set k"),
];

fn std_prim(name: &str) -> Option<&'static str> {
    STD_PRIMS.iter().find(|(n, _)| *n == name).map(|x| x.1)
}

/// Every bytes, text and collection primitive with its signature, for the check.
pub fn std_prim_list() -> Vec<String> {
    STD_PRIMS.iter().map(|(n, s)| format!("{n} : {s}")).collect()
}

/// How many arguments the library primitive `name` takes (0 for arrayEmpty, mapEmpty and setEmpty), or None
/// when it is not one. Lowering calls it as zstd::name once all are given.
pub fn library_arity(name: &str) -> Option<usize> {
    if let Some(p) = fixed_prim(name) {
        return Some(p.count);
    }
    std_prim(name).map(|sig| sig.matches("->").count())
}

/// Whether a library file goes before `program`: not when the program declares a name the file declares (a
/// program written with its own copy of the library, as the standard library's own checks are).
pub fn library_wanted(library: &str, program: &str) -> bool {
    let ours = syntax::top_names(program);
    !syntax::top_names(library).iter().any(|n| ours.contains(n))
}

/// The written argument types and answer of the library primitive `name` ("U8", "Option Bytes",
/// "Result NumberError U8", ...), for lowerings that convert each value themselves.
pub fn library_signature(name: &str) -> Option<(Vec<String>, String)> {
    if let Some(p) = fixed_prim(name) {
        let answer = if p.fails { format!("Result NumberError {}", p.answer) } else { p.answer.to_string() };
        return Some((p.args[..p.count].iter().map(|a| a.to_string()).collect(), answer));
    }
    let mut parts: Vec<String> = std_prim(name)?.split("->").map(|t| t.trim().to_string()).collect();
    let answer = parts.pop()?;
    Some((parts, answer))
}
