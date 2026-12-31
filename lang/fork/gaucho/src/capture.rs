// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

// Capture sets on arrows and scoped grants, over the parsed program (lang/compiler/capture/README.md).
//
// `withNetwork host callback` opens a scope: the callback's parameter is a Network capability that is
// valid only until the callback returns. `withConfig name callback` does the same for typed
// configuration: its parameter is a Config capability, and `setting cfg key` reads one value from it.
// What `setting` returns is plain data and may leave the scope; the Config capability may not. This pass follows every value that holds such a capability,
// directly, as a closure that captured it, or as a fiber started with it, and refuses a program in
// which one leaves its scope: a capability returned from its grant, a closure over it returned, or a
// forked fiber over it that is never joined inside the scope. It also checks capture sets on arrows:
// an arrow with no ability, `a -> b`, takes only a function whose body needs no ability, and every
// declaration's signature must give each ability its body uses (Network for `status`, Config for
// `setting`, Grant for `withNetwork` and `withConfig`, Fork for `fork` and `await` unless the program or library defines a function or class method of
// that name (a user's own `await`, say), Console for `print`, and those of each function it
// calls). Every declaration is checked, used or not, so an unreachable leak cannot hide.
//
// Ordinary Rust: rustc checks it as it is, and the Rattle fork builds it with its Rust dialect.

use crate::syntax::{At, Decl, Expr, Pat, Program, Refusal, TySyn};
use std::collections::{BTreeSet, HashMap};

type R<T> = Result<T, Refusal>;

fn no<T>(at: At, message: String) -> R<T> {
    Err(Refusal { at, message })
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Kind {
    Plain,
    Capability,
    Closure,
    Fiber,
}

/// What the pass knows of a value: its kind, the grant scopes it holds or captured, and for a
/// function the abilities its body needs when it is called.
#[derive(Clone, Debug)]
struct Val {
    kind: Kind,
    scopes: BTreeSet<u32>,
    latent: BTreeSet<String>,
}

impl Val {
    fn plain() -> Val {
        Val { kind: Kind::Plain, scopes: BTreeSet::new(), latent: BTreeSet::new() }
    }
    fn join(mut self, o: Val) -> Val {
        self.kind = self.kind.max(o.kind);
        self.scopes.extend(o.scopes);
        self.latent.extend(o.latent);
        self
    }
}

/// One function body being read: where its locals start, the scopes it captured from outside, and
/// the abilities it needs.
struct Frame {
    base: usize,
    captured: BTreeSet<u32>,
    effects: BTreeSet<String>,
}

fn abilities(text: &Option<String>) -> BTreeSet<String> {
    text.iter().flat_map(|t| t.split(',')).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

fn set_text(s: &BTreeSet<String>) -> String {
    s.iter().cloned().collect::<Vec<_>>().join(", ")
}

/// A type as written, with `extra` abilities added to its outermost arrow.
fn show(p: &Program, t: usize, extra: &BTreeSet<String>) -> String {
    match &p.types[t].0 {
        TySyn::Con(n) | TySyn::Var(n) => n.clone(),
        TySyn::App(a, b) => {
            let arg = match &p.types[*b].0 {
                TySyn::Con(_) | TySyn::Var(_) => show(p, *b, &BTreeSet::new()),
                _ => format!("({})", show(p, *b, &BTreeSet::new())),
            };
            format!("{} {arg}", show(p, *a, &BTreeSet::new()))
        }
        TySyn::Fun(a, b, ab) => {
            let left = match &p.types[*a].0 {
                TySyn::Fun(..) => format!("({})", show(p, *a, &BTreeSet::new())),
                _ => show(p, *a, &BTreeSet::new()),
            };
            let mut all = abilities(ab);
            all.extend(extra.iter().cloned());
            if all.is_empty() {
                format!("{left} -> {}", show(p, *b, &BTreeSet::new()))
            } else {
                format!("{left} ->{{{}}} {}", set_text(&all), show(p, *b, &BTreeSet::new()))
            }
        }
    }
}

fn mentions(p: &Program, t: usize, name: &str) -> bool {
    match &p.types[t].0 {
        TySyn::Con(n) => n == name,
        TySyn::Var(_) => false,
        TySyn::App(a, b) | TySyn::Fun(a, b, _) => mentions(p, *a, name) || mentions(p, *b, name),
    }
}

/// The parameter types, the abilities on each arrow, and the result, of a signature's type.
fn arrows(p: &Program, mut t: usize) -> (Vec<usize>, Vec<BTreeSet<String>>, usize) {
    let (mut params, mut abs) = (Vec::new(), Vec::new());
    while let TySyn::Fun(a, b, ab) = &p.types[t].0 {
        params.push(*a);
        abs.push(abilities(ab));
        t = *b;
    }
    (params, abs, t)
}

/// A scoped grant: the function that opens it, the capability its callback receives, and the
/// operations that use the capability (needing the ability of the same name), with the arguments each takes.
/// `named` is what the grant is given before its callback; the machine's grants (lang/std/host) name nothing.
struct Grant {
    open: &'static str,
    cap: &'static str,
    ops: &'static [(&'static str, usize)],
    named: Option<&'static str>,
}

const GRANTS: [Grant; 4] = [
    Grant { open: "withNetwork", cap: "Network", ops: &[("status", 2)], named: Some("a host") },
    Grant { open: "withConfig", cap: "Config", ops: &[("setting", 2)], named: Some("a name") },
    Grant { open: "withFiles", cap: "Files", ops: &[("readFile", 4), ("listFolder", 3), ("writeFile", 3)], named: None },
    Grant { open: "withProcess", cap: "Process", ops: &[("runProgram", 4)], named: None },
];

/// Whether a type mentions any capability type.
fn holds_capability(p: &Program, t: usize) -> bool {
    GRANTS.iter().any(|g| mentions(p, t, g.cap))
}

struct Pass<'a> {
    p: &'a Program,
    sigs: HashMap<String, usize>,
    // Names the program defines itself (definitions, signatures, class methods): a call to one of
    // these is to that definition, not to the built-in `fork` or `await` of the same name.
    declared: BTreeSet<String>,
    env: Vec<(String, Val)>,
    frames: Vec<Frame>,
    next: u32,
}

impl<'a> Pass<'a> {
    fn need(&mut self, ability: &str) {
        self.frames.last_mut().unwrap().effects.insert(ability.to_string());
    }

    fn local(&mut self, name: &str) -> Option<Val> {
        let i = self.env.iter().rposition(|(n, _)| n == name)?;
        let v = self.env[i].1.clone();
        for f in self.frames.iter_mut() {
            if f.base > i {
                f.captured.extend(v.scopes.iter().copied());
            }
        }
        Some(v)
    }

    /// A function value of a global: no captures, the abilities on its first arrow when called.
    fn global(&self, name: &str) -> Val {
        match self.sigs.get(name) {
            Some(&t) => {
                let (params, abs, _) = arrows(self.p, t);
                if params.is_empty() {
                    Val::plain()
                } else {
                    Val { kind: Kind::Closure, scopes: BTreeSet::new(), latent: abs[0].clone() }
                }
            }
            None => Val::plain(),
        }
    }

    fn bind_pat(&mut self, pat: usize, v: &Val) {
        match &self.p.pats[pat].0 {
            Pat::Var(n) => self.env.push((n.clone(), v.clone())),
            Pat::As(n, q) => {
                self.env.push((n.clone(), v.clone()));
                self.bind_pat(*q, v);
            }
            Pat::Con(_, qs) => {
                for &q in qs.clone().iter() {
                    self.bind_pat(q, v);
                }
            }
            Pat::Or(qs) => {
                if let Some(&q) = qs.first() {
                    self.bind_pat(q, v);
                }
            }
            Pat::Wild | Pat::Lit(_) => {}
        }
    }

    /// A function body read as a value: the body is not run here, so its abilities are latent.
    fn lambda(&mut self, pats: &[(Option<String>, Option<usize>)], body: usize, param: Val) -> R<(Val, Frame)> {
        let mark = self.env.len();
        self.frames.push(Frame { base: mark, captured: BTreeSet::new(), effects: BTreeSet::new() });
        for (name, pat) in pats {
            if let Some(n) = name {
                self.env.push((n.clone(), param.clone()));
            }
            if let Some(q) = pat {
                self.bind_pat(*q, &param);
            }
        }
        let r = self.expr(body);
        self.env.truncate(mark);
        let frame = self.frames.pop().unwrap();
        Ok((r?, frame))
    }

    fn lambda_of(&mut self, e: usize, param: Val) -> R<Option<(Val, Frame)>> {
        match self.p.exprs[e].0.clone() {
            Expr::Lam(n, b) => Ok(Some(self.lambda(&[(Some(n), None)], b, param)?)),
            Expr::PLam(ps, b) => {
                let ps: Vec<_> = ps.iter().map(|&q| (None, Some(q))).collect();
                Ok(Some(self.lambda(&ps, b, param)?))
            }
            _ => Ok(None),
        }
    }

    fn closure(&mut self, e: usize) -> R<Val> {
        let (r, f) = self.lambda_of(e, Val::plain())?.unwrap();
        let _ = r;
        Ok(Val { kind: Kind::Closure, scopes: f.captured, latent: f.effects })
    }

    fn with_grant(&mut self, g: &Grant, at: At, args: &[usize]) -> R<Val> {
        let (open, cap) = (g.open, g.cap);
        self.need("Grant");
        let before = g.named.is_some() as usize;
        if args.len() != before + 1 {
            return no(at, match g.named {
                Some(what) => format!("{open} takes {what} and a callback"),
                None => format!("{open} takes a callback"),
            });
        }
        for &a in &args[..before] {
            self.expr(a)?;
        }
        let scope = self.next;
        self.next += 1;
        let net = Val { kind: Kind::Capability, scopes: [scope].into_iter().collect(), latent: BTreeSet::new() };
        let cb = args[before];
        let cat = self.p.exprs[cb].1;
        let (result, effects) = match self.lambda_of(cb, net)? {
            Some((r, f)) => (r, f.effects),
            None => {
                let name = match &self.p.exprs[cb].0 {
                    Expr::Var(n) if self.local(n).is_none() => n.clone(),
                    _ => return no(cat, format!("{open} takes a lambda or a named function as its callback")),
                };
                let Some(&t) = self.sigs.get(&name) else {
                    return no(cat, format!("{name} needs a signature to be a {open} callback"));
                };
                let (params, abs, res) = arrows(self.p, t);
                if params.is_empty() {
                    return no(cat, format!("{name} is not a function of the {cap} capability"));
                }
                let kind = if mentions(self.p, res, cap) {
                    if let TySyn::Fun(..) = self.p.types[res].0 { Kind::Closure } else { Kind::Capability }
                } else {
                    Kind::Plain
                };
                let mut scopes = BTreeSet::new();
                if kind != Kind::Plain {
                    scopes.insert(scope);
                }
                (Val { kind, scopes, latent: BTreeSet::new() }, abs[0].clone())
            }
        };
        // The callback runs now: what it needs beyond the capability it was given, the caller needs.
        for a in effects {
            if a != cap {
                self.need(&a);
            }
        }
        if result.scopes.contains(&scope) {
            let message = match result.kind {
                Kind::Closure => format!("returned closure captures {cap} outside its {open} grant"),
                Kind::Fiber => format!("forked fiber captures {cap} and may outlive its {open} grant"),
                _ => format!("{cap} capability outlives its {open} grant"),
            };
            return no(cat, message);
        }
        Ok(result)
    }

    fn call(&mut self, at: At, head: usize, args: &[usize]) -> R<Val> {
        let name = match &self.p.exprs[head].0 {
            Expr::Var(n) => Some(n.clone()),
            _ => None,
        };
        let is_local = name.as_ref().map(|n| self.env.iter().any(|(m, _)| m == n)).unwrap_or(false);
        if let (Some(n), false) = (&name, is_local) {
            let own = self.declared.contains(n.as_str());
            if let Some(g) = GRANTS.iter().find(|g| g.open == n && !own) {
                return self.with_grant(g, at, args);
            }
            let operation = GRANTS.iter().find_map(|g| g.ops.iter().find(|o| o.0 == n && !own).map(|o| (g, o.1)));
            if let Some((g, takes)) = operation {
                {
                    let mut scopes = BTreeSet::new();
                    for &a in args {
                        scopes.extend(self.expr(a)?.scopes);
                    }
                    if args.len() < takes {
                        // Partly applied, it is a function that holds what it was given so far.
                        let latent = [g.cap.to_string()].into_iter().collect();
                        return Ok(Val { kind: Kind::Closure, scopes, latent });
                    }
                    // What the operation returns is data: it holds no capability.
                    self.need(g.cap);
                    return Ok(Val::plain());
                }
            }
            let builtin = if self.declared.contains(n.as_str()) { "" } else { n.as_str() };
            match builtin {
                "fork" => {
                    self.need("Fork");
                    let mut v = Val::plain();
                    for &a in args {
                        let t = self.expr(a)?;
                        // The child runs what its thunk needs, under the caller's grants.
                        for e in t.latent.clone() {
                            self.need(&e);
                        }
                        v.scopes.extend(t.scopes);
                    }
                    v.kind = Kind::Fiber;
                    return Ok(v);
                }
                "await" => {
                    self.need("Fork");
                    for &a in args {
                        self.expr(a)?;
                    }
                    return Ok(Val::plain());
                }
                "print" => {
                    self.need("Console");
                    for &a in args {
                        self.expr(a)?;
                    }
                    return Ok(Val::plain());
                }
                _ => {}
            }
            if let Some(&t) = self.sigs.get(n) {
                let (params, abs, res) = arrows(self.p, t);
                let mut scopes = BTreeSet::new();
                for (i, &a) in args.iter().enumerate() {
                    let v = self.expr(a)?;
                    scopes.extend(v.scopes.iter().copied());
                    if let Some(&pt) = params.get(i) {
                        if let TySyn::Fun(_, _, ab) = &self.p.types[pt].0 {
                            let allowed = abilities(ab);
                            let extra: BTreeSet<String> = v.latent.difference(&allowed).cloned().collect();
                            if v.kind == Kind::Closure && !extra.is_empty() {
                                let at = self.p.exprs[a].1;
                                return no(at, format!("expected {}, found {}", show(self.p, pt, &BTreeSet::new()), show(self.p, pt, &extra)));
                            }
                        }
                    }
                }
                for ab in abs.iter().take(args.len().max(1)) {
                    for e in ab.clone() {
                        self.need(&e);
                    }
                }
                let rest = if args.len() < params.len() { None } else { Some(res) };
                return Ok(match rest {
                    None => Val { kind: Kind::Closure, scopes, latent: abs[args.len()].clone() },
                    Some(r) if holds_capability(self.p, r) => {
                        let kind = if let TySyn::Fun(..) = self.p.types[r].0 { Kind::Closure } else { Kind::Capability };
                        Val { kind, scopes, latent: BTreeSet::new() }
                    }
                    Some(_) => Val::plain(),
                });
            }
        }
        // A local function, an immediately applied lambda, or a name the pass does not know.
        let h = self.expr(head)?;
        for e in h.latent.clone() {
            self.need(&e);
        }
        for &a in args {
            self.expr(a)?;
        }
        Ok(Val::plain())
    }

    fn expr(&mut self, e: usize) -> R<Val> {
        let (node, at) = self.p.exprs[e].clone();
        match node {
            Expr::Nat(_) | Expr::Text(_) | Expr::Bool(_) | Expr::Unit | Expr::Con(_) => Ok(Val::plain()),
            Expr::Var(n) => match self.local(&n) {
                Some(v) => Ok(v),
                None => Ok(self.global(&n)),
            },
            Expr::App(h, args) => self.call(at, h, &args),
            Expr::Op(_, a, b) => {
                self.expr(a)?;
                self.expr(b)?;
                Ok(Val::plain())
            }
            Expr::Lam(..) | Expr::PLam(..) => self.closure(e),
            Expr::Let(n, a, b) => {
                let v = self.expr(a)?;
                self.env.push((n, v));
                let r = self.expr(b);
                self.env.pop();
                r
            }
            Expr::PLet(q, a, b) => {
                let v = self.expr(a)?;
                let mark = self.env.len();
                self.bind_pat(q, &v);
                let r = self.expr(b);
                self.env.truncate(mark);
                r
            }
            Expr::If(c, a, b) => {
                self.expr(c)?;
                let x = self.expr(a)?;
                Ok(x.join(self.expr(b)?))
            }
            Expr::Match(s, arms) => {
                let v = self.expr(s)?;
                let mut out: Option<Val> = None;
                for arm in arms {
                    let mark = self.env.len();
                    self.bind_pat(arm.pat, &v);
                    if let Some(g) = arm.guard {
                        self.expr(g)?;
                    }
                    let r = self.expr(arm.body);
                    self.env.truncate(mark);
                    let r = r?;
                    out = Some(match out {
                        Some(o) => o.join(r),
                        None => r,
                    });
                }
                Ok(out.unwrap_or_else(Val::plain))
            }
            Expr::Seq(a, b) => {
                self.expr(a)?;
                self.expr(b)
            }
        }
    }
}

/// Checks every declaration of a parsed program: no grant's capability leaves its scope, a function
/// handed to a bare arrow needs no ability, and each signature gives every ability its body uses.
pub fn check(p: &Program) -> Result<(), Refusal> {
    let mut sigs = HashMap::new();
    let mut declared = BTreeSet::new();
    for d in &p.decls {
        match d {
            Decl::Sig(n, s, _) => {
                sigs.insert(n.clone(), s.ty);
                declared.insert(n.clone());
            }
            Decl::Def(def) => {
                declared.insert(def.name.clone());
            }
            Decl::Class(_, _, _, ms, _) => {
                declared.extend(ms.iter().map(|m| m.name.clone()));
            }
            _ => {}
        }
    }
    // Only fork, await and the machine's names give way to the program's own definitions; print stays the console's.
    declared.retain(|n| n == "fork" || n == "await" || GRANTS.iter().any(|g| g.named.is_none() && (g.open == n || g.ops.iter().any(|o| o.0 == n))));
    let mut pass = Pass { p, sigs, declared, env: Vec::new(), frames: Vec::new(), next: 0 };
    for d in &p.decls {
        let Decl::Def(def) = d else { continue };
        let ty = pass.sigs.get(&def.name).copied();
        let (params, abs, _) = match ty {
            Some(t) => arrows(p, t),
            None => (Vec::new(), Vec::new(), 0),
        };
        pass.env.clear();
        pass.frames.push(Frame { base: 0, captured: BTreeSet::new(), effects: BTreeSet::new() });
        for (i, &q) in def.pats.iter().enumerate() {
            // A capability received as a parameter is the caller's to scope.
            let v = match params.get(i) {
                Some(&t) if holds_capability(p, t) && !matches!(p.types[t].0, TySyn::Fun(..)) => {
                    Val { kind: Kind::Capability, scopes: BTreeSet::new(), latent: BTreeSet::new() }
                }
                Some(&t) if matches!(p.types[t].0, TySyn::Fun(..)) => {
                    let (_, a, _) = arrows(p, t);
                    Val { kind: Kind::Closure, scopes: BTreeSet::new(), latent: a[0].clone() }
                }
                _ => Val::plain(),
            };
            pass.bind_pat(q, &v);
        }
        let r = pass.expr(def.body);
        let frame = pass.frames.pop().unwrap();
        r?;
        if ty.is_none() {
            continue;
        }
        // The arrows the definition's parameters take, or its first for main's Unit form.
        let mut given = BTreeSet::new();
        for a in abs.iter().take(def.pats.len().max(1)) {
            given.extend(a.iter().cloned());
        }
        let missing: BTreeSet<String> = frame.effects.difference(&given).cloned().collect();
        if let Some(a) = missing.iter().next() {
            return no(def.at, format!("{} uses the {a} ability, which its signature does not give", def.name));
        }
    }
    Ok(())
}
