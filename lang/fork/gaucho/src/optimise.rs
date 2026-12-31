// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Rewrites over checked, linked Gaucho bodies before lowering: an Effect run where it
//! is made is fused into plain code (bind of pure becomes let, map of pure under bind
//! becomes a nested let, raise short-circuits and recover keeps the innermost handler),
//! self calls in tail position are found so lowering can turn them into loops, and
//! lists of unary Nat functions are recognised by shape with the reads that may move.

use crate::bindings::{Binder, Ref, Slot};
use crate::check::{self, Checker, Target, C};
use crate::linked::Function;
use crate::syntax::{At, TySyn};
use std::collections::{HashMap, HashSet};

pub mod tail {
    use super::*;

#[derive(Debug)]
pub struct TailCall {
    pub node: usize,
    /// Evaluate left to right into temporaries before replacing any parameter.
    pub arguments: Vec<usize>,
}

/// For a checked, linked tree. Keep sites per specialization, since several
/// dictionary choices can share the same syntax. Recompute after rewriting.
pub fn self_calls(core: &[(C, At)], graph: &[Function], owner: usize) -> Vec<TailCall> {
    let f = &graph[owner];
    let arity = f.body.params.len();
    let mut pending = vec![f.root];
    let mut sites = Vec::new();
    while let Some(node) = pending.pop() {
        match &core[node].0 {
            C::Let(_, _, last) | C::Seq(_, last) => pending.push(*last),
            C::If(_, yes, no) => {
                pending.push(*no);
                pending.push(*yes);
            }
            C::Match(_, arms) => {
                for (_, result) in arms.iter().rev() {
                    pending.push(*result);
                }
            }
            C::App(_, _) => {
                // Parentheses can split one call into (f a) b. Stop at
                // exactly the linked head, never an alias or a local.
                let mut head = node;
                let mut arguments = Vec::new();
                while let C::App(next, group) = &core[head].0 {
                    arguments.extend(group.iter().rev().copied());
                    head = *next;
                }
                if arity > 0 && arguments.len() == arity && f.functions.get(&head) == Some(&owner) {
                    arguments.reverse();
                    sites.push(TailCall { node, arguments });
                }
            }
            // A lambda begins a separate return context.
            C::Lam(..)
            | C::Op(..)
            | C::Var(_)
            | C::Con(_)
            | C::Nat(_)
            | C::Text(_)
            | C::Bool(_)
            | C::Unit => {}
        }
    }
    sites
}
}

pub mod fusion {
    use super::*;

pub fn method(c: &Checker, target: &Target, class: &str, name: &str) -> bool {
    let Target::Method { instance, member } = *target else {
        return false;
    };
    let def = c.member(instance, member);
    c.instance_of(class, "Effect") == Some(instance) && def.at.file == 0 && def.name == name
}

pub fn run(c: &Checker, target: &Target) -> bool {
    matches!(target,Target::Def(name) if name=="run")
        && c.unit
            .decls
            .iter()
            .any(|d| matches!(d,check::CDecl::Def(def) if def.name=="run" && def.at.file==0))
}

// Only result positions of a producer entered through prelude run.
// This subset has no storage or indirect use of an Effect.
pub fn fuse(
    c: &mut Checker,
    graph: &mut [Function],
    owner: usize,
    mut pending: Vec<usize>,
) -> Plan {
    let mut plan = Plan::default();
    while let Some(n) = pending.pop() {
        let f = &graph[owner];
        let is = |h: &usize, class, name| {
            f.functions
                .get(h)
                .is_some_and(|&i| method(c, &graph[i].target, class, name))
        };
        match c.unit.core[n].0.clone() {
            C::If(_, a, b) => pending.extend([a, b]),
            C::Seq(_, b) | C::Let(_, _, b) => pending.push(b),
            C::Match(_, arms) => pending.extend(arms.into_iter().map(|(_, b)| b)),
            C::App(h, args) if is(&h, "Applicative", "pure") && args.len() == 1 => {
                plan.ok.insert(h);
            }
            C::App(h, args) if is(&h, "MonadError", "raise") && args.len() == 1 => {
                plan.err.insert(h);
            }
            C::App(h, args)
                if (is(&h, "Monad", "bind") || is(&h, "MonadError", "recover"))
                    && args.len() == 2 =>
            {
                let lam = args[1];
                if matches!(c.unit.core[lam].0, C::Var(_)) {
                    // A named continuation: bind m k becomes bind m (\x -> k x).
                    let l = eta(c, graph, owner, lam);
                    c.unit.core[n].0 = C::App(h, vec![args[0], l]);
                    pending.push(n);
                    continue;
                }
                let C::Lam(name, body) = c.unit.core[lam].0.clone() else {
                    continue;
                };
                let slot = f.body.binds[&lam];
                let input = args[0];
                let recover = is(&h, "MonadError", "recover");
                let (p, xs) = match &c.unit.core[input].0 {
                    C::App(p, xs) => (*p, xs.as_slice()),
                    _ => (usize::MAX, &[][..]),
                };
                let pure = is(&p, "Applicative", "pure") && xs.len() == 1;
                let raised = is(&p, "MonadError", "raise") && xs.len() == 1;
                if (recover && pure) || (!recover && raised) {
                    c.unit.core[n].0 = c.unit.core[input].0.clone();
                    pending.push(n);
                    continue;
                }
                // bind (map (λv. g) (pure x)) (λy. k)
                // becomes let y = (let v = x in g) in k.
                let value = if pure || raised {
                    xs[0]
                } else if !recover && is(&p, "Functor", "map") && xs.len() == 2 {
                    let (g, m) = (xs[0], xs[1]);
                    if matches!(c.unit.core[g].0, C::Var(_)) {
                        let l = eta(c, graph, owner, g);
                        c.unit.core[input].0 = C::App(p, vec![l, m]);
                        pending.push(n);
                        continue;
                    }
                    let C::Lam(param, mapped) = c.unit.core[g].0.clone() else {
                        continue;
                    };
                    let pure_input = match &c.unit.core[m].0 {
                        C::App(pure, values) => is(pure, "Applicative", "pure") && values.len() == 1,
                        _ => false,
                    };
                    if !pure_input {
                        // bind (map (\v -> g) m) (\y -> k) becomes bind m (\v -> let y = g in k),
                        // so m runs first, then g, then k, as before.
                        let at = c.unit.core[n].1;
                        let inner = c.unit.core.len();
                        c.unit.core.push((C::Let(name, mapped, body), at));
                        let outer = c.unit.core.len();
                        c.unit.core.push((C::Lam(param, inner), at));
                        let b = &mut graph[owner].body;
                        let (gs, ks) = (b.binds[&g], b.binds[&lam]);
                        b.binds.insert(inner, ks);
                        b.binds.insert(outer, gs);
                        let mut caps = b.captures.get(&g).cloned().unwrap_or_default();
                        for s in b.captures.get(&lam).cloned().unwrap_or_default() {
                            if s != gs && !caps.contains(&s) {
                                caps.push(s);
                            }
                        }
                        b.captures.insert(outer, caps);
                        c.unit.core[n].0 = C::App(h, vec![m, outer]);
                        pending.push(n);
                        continue;
                    }
                    let C::App(_, values) = &c.unit.core[m].0 else {
                        continue;
                    };
                    let inner_slot = f.body.binds[&xs[0]];
                    c.unit.core[input].0 = C::Let(param, values[0], mapped);
                    graph[owner].body.binds.insert(input, inner_slot);
                    input
                } else {
                    // Only the selected branch is in result position. The
                    // other constructor passes through unchanged at emission.
                    let at = c.unit.core[n].1;
                    let tag = if recover { "Err" } else { "Ok" };
                    let pattern = check::FlatPat::Con(tag.into(), vec![(name, at)], at);
                    c.unit.core[n].0 = C::Match(input, vec![(pattern, body)]);
                    graph[owner].body.arms.insert(n, vec![vec![Some(slot)]]);
                    plan.passthrough
                        .insert(n, if recover { "Ok" } else { "Err" });
                    pending.extend([input, body]);
                    continue;
                };
                c.unit.core[n].0 = C::Let(name, value, body);
                graph[owner].body.binds.insert(n, slot);
                pending.push(body);
            }
            C::App(h, _) => {
                plan.calls.insert(h);
            }
            // A named Effect value in result position runs here.
            C::Var(_) if f.functions.contains_key(&n) => {
                plan.calls.insert(n);
            }
            _ => {}
        }
    }
    plan
}

/// Wraps a named function k as \x -> k x, with a fresh slot, so the fusions above see a lambda.
fn eta(c: &mut Checker, graph: &mut [Function], owner: usize, k: usize) -> usize {
    let at = c.unit.core[k].1;
    let b = &mut graph[owner].body;
    let slot = b.slots.len();
    let name = format!("eta{slot}");
    let var = c.unit.core.len();
    c.unit.core.push((C::Var(name.clone()), at));
    let app = c.unit.core.len();
    c.unit.core.push((C::App(k, vec![var]), at));
    let lam = c.unit.core.len();
    c.unit.core.push((C::Lam(name.clone(), app), at));
    b.slots.push(Slot { name, at, binder: Binder::Lam, node: Some(lam) });
    b.refs.insert(var, Ref::Local(slot));
    b.binds.insert(lam, slot);
    let caps = match b.refs.get(&k) {
        Some(Ref::Local(s)) => vec![*s],
        _ => vec![],
    };
    b.captures.insert(lam, caps);
    lam
}

#[derive(Default)]
pub struct Plan {
    pub ok: HashSet<usize>,
    pub err: HashSet<usize>,
    pub calls: HashSet<usize>,
    pub passthrough: HashMap<usize, &'static str>,
}

}

pub mod lists {
    use super::*;

// Recognize the declaration, independent of the type and constructor names.
pub fn shapes(c: &Checker) -> impl Iterator<Item = (&str, &str, &str)> {
    let types = &c.unit.src.types;
    c.unit.decls.iter().filter_map(move |decl| {
        let check::CDecl::Data(name, params, ctors, _) = decl else {
            return None;
        };
        let [a, b] = ctors.as_slice() else {
            return None;
        };
        let (nil, cons) = if a.fields.is_empty() { (a, b) } else { (b, a) };
        if !params.is_empty() || !nil.fields.is_empty() {
            return None;
        }
        let &[head, tail] = cons.fields.as_slice() else {
            return None;
        };
        let TySyn::Fun(x, y, _) = types[head].0 else {
            return None;
        };
        if ![x, y]
            .iter()
            .all(|&i| matches!(&types[i].0,TySyn::Con(k) if k=="Nat"))
            || !matches!(&types[tail].0,TySyn::Con(k) if k==name)
        {
            return None;
        }
        Some((name.as_str(), nil.name.as_str(), cons.name.as_str()))
    })
}

// Mark final reads so push/pop can reuse the vector across tail jumps.
// Earlier reads clone. Lambda bodies keep their captures for repeated calls.
pub struct Moves(HashSet<usize>);

impl Moves {
    pub fn contains(&self, node: usize) -> bool {
        self.0.contains(&node)
    }
}

pub fn moves(c: &Checker, f: &Function) -> Moves {
    let mut pending = vec![f.root];
    let mut live = HashSet::new();
    let mut moves = HashSet::new();
    while let Some(n) = pending.pop() {
        match &c.unit.core[n].0 {
            C::Var(_) => {
                if let Ref::Local(s) = f.body.refs[&n] {
                    if live.insert(s) {
                        moves.insert(n);
                    }
                }
            }
            C::Lam(..) => live.extend(f.body.captures[&n].iter().copied()),
            C::If(a, b, d) => pending.extend([*a, *b, *d]),
            C::Seq(a, b) | C::Let(_, a, b) | C::Op(_, a, b) => pending.extend([*a, *b]),
            C::App(h, args) => {
                pending.push(*h);
                pending.extend(args);
            }
            C::Match(s, arms) => {
                pending.push(*s);
                pending.extend(arms.iter().map(|(_, b)| *b));
            }
            C::Nat(_) | C::Bool(_) | C::Text(_) | C::Unit | C::Con(_) => {}
        }
    }
    Moves(moves)
}
}
