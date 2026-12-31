// Gaucho's binder slots: every name a checked body uses is resolved once, for lowering. A local becomes the
// slot of the binder that is in scope where it is used (parameters, lambdas, lets and match arms, the
// innermost one winning, so shadowing needs no renaming); any other name stays global, by name, so the
// dictionaries the checker saved on that node still say which instance or specialisation it calls.
// A lambda lists the outer slots it captures, in the order it first uses them, so closure conversion
// knows what to copy into its environment. Ordinary Rust over the checker's expressions (check.rs).

use crate::check::{CDecl, CDef, FlatPat, Unit, C};
use crate::syntax::{At, TySyn};
use std::collections::HashMap;

/// What introduced a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binder {
    Param,
    Lam,
    Let,
    /// A whole-value arm (`x ->`) or a constructor field of a flat match arm.
    Arm,
}

#[derive(Clone, Debug)]
pub struct Slot {
    pub name: String,
    pub at: At,
    pub binder: Binder,
    /// The node that binds it: the lambda, the let or the match; none for a parameter.
    pub node: Option<usize>,
}

/// What a `C::Var` node stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ref {
    Local(usize),
    /// A definition, method, constructor function or primitive, looked up by name; the checker's
    /// evidence on the node is untouched.
    Global(String),
}

/// One definition's body with every name resolved.
#[derive(Clone, Debug, Default)]
pub struct Body {
    pub params: Vec<usize>,
    pub slots: Vec<Slot>,
    /// Every variable node of the body and what it stands for.
    pub refs: HashMap<usize, Ref>,
    /// The slot each lambda binds and let introduces, by node.
    pub binds: HashMap<usize, usize>,
    /// For each match node, per arm, the slots that arm binds in field order (none for `_`).
    pub arms: HashMap<usize, Vec<Vec<Option<usize>>>>,
    /// For each lambda node, the outer slots it uses, in the order first used.
    pub captures: HashMap<usize, Vec<usize>>,
}

struct Walk<'a> {
    core: &'a [(C, At)],
    out: Body,
    scope: Vec<(String, usize)>,
    /// Open lambdas, innermost last: the node and the scope depth at which its own binder starts.
    lams: Vec<(usize, usize)>,
    seen: Vec<bool>,
}

impl<'a> Walk<'a> {
    fn bind(&mut self, name: &str, at: At, binder: Binder, node: Option<usize>) -> usize {
        self.out.slots.push(Slot { name: name.to_string(), at, binder, node });
        let slot = self.out.slots.len() - 1;
        self.scope.push((name.to_string(), slot));
        slot
    }

    fn lookup(&self, name: &str) -> Option<(usize, usize)> {
        self.scope.iter().enumerate().rev().find(|(_, (n, _))| n == name).map(|(depth, (_, s))| (depth, *s))
    }

    fn expr(&mut self, e: usize) -> Result<(), String> {
        if self.seen[e] {
            return Err(format!("node {e} is reached twice; its names could resolve differently"));
        }
        self.seen[e] = true;
        match self.core[e].0.clone() {
            C::Var(name) => {
                let r = match self.lookup(&name) {
                    Some((depth, slot)) => {
                        // Every open lambda whose binder came after this slot's captures it.
                        for (lam, start) in self.lams.iter().rev() {
                            if depth >= *start {
                                break;
                            }
                            let list = self.out.captures.get_mut(lam).unwrap();
                            if !list.contains(&slot) {
                                list.push(slot);
                            }
                        }
                        Ref::Local(slot)
                    }
                    None => Ref::Global(name),
                };
                self.out.refs.insert(e, r);
            }
            C::App(f, args) => {
                self.expr(f)?;
                for a in args {
                    self.expr(a)?;
                }
            }
            C::Lam(name, body) => {
                let start = self.scope.len();
                self.out.captures.insert(e, Vec::new());
                self.lams.push((e, start));
                let at = self.core[e].1;
                let slot = self.bind(&name, at, Binder::Lam, Some(e));
                self.out.binds.insert(e, slot);
                self.expr(body)?;
                self.scope.truncate(start);
                self.lams.pop();
            }
            C::Let(name, value, body) => {
                // Not recursive: the value sees only what was in scope before the let.
                self.expr(value)?;
                let start = self.scope.len();
                let at = self.core[e].1;
                let slot = self.bind(&name, at, Binder::Let, Some(e));
                self.out.binds.insert(e, slot);
                self.expr(body)?;
                self.scope.truncate(start);
            }
            C::Seq(a, b) | C::Op(_, a, b) => {
                self.expr(a)?;
                self.expr(b)?;
            }
            C::If(a, b, c) => {
                self.expr(a)?;
                self.expr(b)?;
                self.expr(c)?;
            }
            C::Match(scrut, arms) => {
                self.expr(scrut)?;
                let mut per = Vec::new();
                for (pat, body) in arms {
                    let start = self.scope.len();
                    let names: Vec<(String, At)> = match pat {
                        FlatPat::Var(n, w) => vec![(n, w)],
                        FlatPat::Con(_, fields, _) => fields,
                    };
                    let mut slots = Vec::new();
                    for (n, w) in names {
                        // `_` binds nothing, as in the checker.
                        slots.push(if n == "_" { None } else { Some(self.bind(&n, w, Binder::Arm, Some(e))) });
                    }
                    per.push(slots);
                    self.expr(body)?;
                    self.scope.truncate(start);
                }
                self.out.arms.insert(e, per);
            }
            C::Nat(_) | C::Text(_) | C::Bool(_) | C::Unit | C::Con(_) => {}
        }
        Ok(())
    }
}

/// Resolve one definition's names against its parameters, over the checked expressions.
pub fn resolve(core: &[(C, At)], def: &CDef) -> Result<Body, String> {
    let mut w = Walk { core, out: Body::default(), scope: Vec::new(), lams: Vec::new(), seen: vec![false; core.len()] };
    for (name, at) in &def.params {
        let slot = w.bind(name, *at, Binder::Param, None);
        w.out.params.push(slot);
    }
    w.expr(def.body).map_err(|e| format!("{}: {e}", def.name))?;
    Ok(w.out)
}

fn head_name(unit: &Unit, mut t: usize) -> String {
    loop {
        match &unit.src.types[t].0 {
            TySyn::App(f, _) => t = *f,
            TySyn::Con(n) | TySyn::Var(n) => return n.clone(),
            TySyn::Fun(..) => return String::from("->"),
        }
    }
}

/// Every top-level definition and instance method of a checked unit, with its resolved body, in
/// declaration order. Methods are named `Class Head.member`.
pub fn resolve_unit(unit: &Unit) -> Result<Vec<(String, Body)>, String> {
    let mut out = Vec::new();
    for d in &unit.decls {
        match d {
            CDecl::Def(def) => out.push((def.name.clone(), resolve(&unit.core, def)?)),
            CDecl::Instance(class, heads, members, _) => {
                let head = heads.first().map(|t| head_name(unit, *t)).unwrap_or_default();
                for m in members {
                    out.push((format!("{class} {head}.{}", m.name), resolve(&unit.core, m)?));
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

/// The body as text, each local written `name#slot` and each global `@name`, each lambda with the slots it
/// captures: one line a check can compare exactly.
pub fn show(core: &[(C, At)], body: &Body, e: usize) -> String {
    let s = |e: usize| show(core, body, e);
    let local = |slot: usize| format!("{}#{slot}", body.slots[slot].name);
    match &core[e].0 {
        C::Nat(n) => n.to_string(),
        C::Text(t) => format!("{t:?}"),
        C::Bool(b) => b.to_string(),
        C::Unit => String::from("()"),
        C::Var(_) => match &body.refs[&e] {
            Ref::Local(slot) => local(*slot),
            Ref::Global(n) => format!("@{n}"),
        },
        C::Con(n) => n.clone(),
        C::App(f, args) => format!("({} {})", s(*f), args.iter().map(|a| s(*a)).collect::<Vec<_>>().join(" ")),
        C::Lam(_, b) => {
            let caps: Vec<String> = body.captures[&e].iter().map(|c| local(*c)).collect();
            format!("(\\{} [{}] -> {})", local(body.binds[&e]), caps.join(" "), s(*b))
        }
        C::Let(_, v, b) => format!("(let {} = {} in {})", local(body.binds[&e]), s(*v), s(*b)),
        C::Seq(a, b) => format!("({}; {})", s(*a), s(*b)),
        C::If(a, b, c) => format!("(if {} then {} else {})", s(*a), s(*b), s(*c)),
        C::Op(o, a, b) => format!("({} {o} {})", s(*a), s(*b)),
        C::Match(x, arms) => {
            let per = &body.arms[&e];
            let shown: Vec<String> = arms
                .iter()
                .zip(per)
                .map(|((p, b), slots)| {
                    let names: Vec<String> = slots.iter().map(|x| x.map(local).unwrap_or_else(|| String::from("_"))).collect();
                    let pat = match p {
                        FlatPat::Var(..) => names.join(" "),
                        FlatPat::Con(c, ..) => [vec![c.clone()], names].concat().join(" "),
                    };
                    format!("{pat} -> {}", s(*b))
                })
                .collect();
            format!("(match {} with {})", s(*x), shown.join(" | "))
        }
    }
}
