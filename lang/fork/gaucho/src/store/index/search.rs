// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

// Bounded expression search over a supplied scope. Expressions are built
// bottom up by cost (the number of names used), typed with a small first
// order unifier over the indexed signatures, and every candidate that fits
// the goal is rechecked by Gaucho itself before it is offered. Class
// constraints are left to that recheck, so a structurally fitting call
// with no instance is never offered. A step budget and a cancel file stop
// the search; what was already rechecked is still reported.
use super::{checked, Signature, Source, Type};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum T {
    Con(String),
    Var(usize),
    App(Box<T>, Box<T>),
    Arrow(Box<T>, BTreeSet<String>, Box<T>),
}

fn from(t: &Type) -> T {
    match t {
        Type::Con(c) => T::Con(c.clone()),
        Type::Var(i) => T::Var(*i),
        Type::App(a, b) => T::App(from(a).into(), from(b).into()),
        Type::Arrow(a, r, b) => T::Arrow(from(a).into(), r.clone(), from(b).into()),
    }
}

type Subst = BTreeMap<usize, T>;

fn resolve(t: &T, s: &Subst) -> T {
    match t {
        T::Var(i) => match s.get(i) { Some(u) => resolve(u, s), None => t.clone() },
        T::Con(_) => t.clone(),
        T::App(a, b) => T::App(resolve(a, s).into(), resolve(b, s).into()),
        T::Arrow(a, r, b) => T::Arrow(resolve(a, s).into(), r.clone(), resolve(b, s).into()),
    }
}

fn occurs(i: usize, t: &T) -> bool {
    match t {
        T::Var(j) => *j == i,
        T::Con(_) => false,
        T::App(a, b) | T::Arrow(a, _, b) => occurs(i, a) || occurs(i, b),
    }
}

fn unify(a: &T, b: &T, s: &mut Subst) -> bool {
    let (a, b) = (resolve(a, s), resolve(b, s));
    match (&a, &b) {
        (T::Var(i), T::Var(j)) if i == j => true,
        (T::Var(i), t) | (t, T::Var(i)) => {
            if occurs(*i, t) { return false; }
            s.insert(*i, t.clone());
            true
        }
        (T::Con(x), T::Con(y)) => x == y,
        (T::App(f, x), T::App(g, y)) => unify(f, g, s) && unify(x, y, s),
        (T::Arrow(a1, r1, b1), T::Arrow(a2, r2, b2)) => r1 == r2 && unify(a1, a2, s) && unify(b1, b2, s),
        _ => false,
    }
}

// Number variables by first occurrence, so equal shapes print and compare equal.
fn normal(t: &T, map: &mut BTreeMap<usize, usize>) -> T {
    match t {
        T::Var(i) => { let n = map.len(); T::Var(*map.entry(*i).or_insert(n)) }
        T::Con(_) => t.clone(),
        T::App(a, b) => T::App(normal(a, map).into(), normal(b, map).into()),
        T::Arrow(a, r, b) => T::Arrow(normal(a, map).into(), r.clone(), normal(b, map).into()),
    }
}

fn shift(t: &T, by: usize) -> T {
    match t {
        T::Var(i) => T::Var(i + by),
        T::Con(_) => t.clone(),
        T::App(a, b) => T::App(shift(a, by).into(), shift(b, by).into()),
        T::Arrow(a, r, b) => T::Arrow(shift(a, by).into(), r.clone(), shift(b, by).into()),
    }
}

fn vars(t: &T) -> usize {
    match t {
        T::Var(i) => i + 1,
        T::Con(_) => 0,
        T::App(a, b) | T::Arrow(a, _, b) => vars(a).max(vars(b)),
    }
}

#[derive(Clone)]
struct Term { text: String, ty: T, needs: BTreeSet<String>, applied: bool }

fn apply(f: &Term, x: &Term) -> Option<Term> {
    let T::Arrow(a, r, b) = &f.ty else { return None };
    let mut s = Subst::new();
    if !unify(a, &shift(&x.ty, vars(&f.ty)), &mut s) { return None; }
    let ty = normal(&resolve(b, &s), &mut BTreeMap::new());
    let needs = f.needs.union(&x.needs).chain(r.iter()).cloned().collect();
    let arg = if x.applied { format!("({})", x.text) } else { x.text.clone() };
    Some(Term { text: format!("{} {arg}", f.text), ty, needs, applied: true })
}

pub struct Options { pub cost: usize, pub limit: usize, pub budget: usize, pub cancel: Option<String>, pub abilities: BTreeSet<String> }

pub enum Stop { Done, Limit, Budget, Cancelled }

// Returns the accepted expressions with their cost, and why the search stopped.
pub fn search(
    names: &BTreeMap<String, &Signature>,
    files: &mut Vec<Source>,
    scope: &[String],
    goal_text: &str,
    goal: &Signature,
    o: &Options,
) -> Result<(Vec<(usize, String)>, Stop, usize, usize), String> {
    if !goal.dictionaries.is_empty() || !goal.ty.ground() || goal_text.contains(['\n', '\r']) {
        return Err("expected one concrete goal type without constraints".into());
    }
    let goal = from(&goal.ty);
    let mut atoms = Vec::new();
    for n in scope {
        let ty = if n == "showNat" {
            // The checker's builtin: Nat -> Text, no ability.
            T::Arrow(T::Con("Nat".into()).into(), BTreeSet::new(), T::Con("Text".into()).into())
        } else {
            from(&names.get(n).ok_or_else(|| format!("{n} is not a signature or class method in this unit"))?.ty)
        };
        atoms.push(Term { text: n.clone(), ty, needs: BTreeSet::new(), applied: false });
    }
    let mut probe = String::from("holeProbe");
    while files.iter().any(|(_, src, _)| src.contains(&probe)) { probe.push('x'); }
    let sig = |g: &str| {
        let ab: Vec<_> = o.abilities.iter().cloned().collect();
        if ab.is_empty() { format!("{probe} : Unit -> ({g})\n") } else { format!("{probe} : Unit ->{{{}}} ({g})\n", ab.join(", ")) }
    };
    files.push((crate::syntax::modules::STAND_IN.into(), format!("{}{probe} u = {probe} u\n", sig(goal_text)), false));
    let valid = checked(files);
    if let Err(e) = valid { files.pop(); return Err(e); }
    let cancelled = || o.cancel.as_ref().is_some_and(|p| Path::new(p).exists());
    let (mut found, mut steps, mut rechecked) = (Vec::new(), 0usize, 0usize);
    let mut levels: Vec<Vec<Term>> = vec![Vec::new(), atoms];
    let mut stop = Stop::Done;
    'cost: for c in 1..=o.cost {
        if c >= 2 {
            let mut next = Vec::new();
            for i in 1..c {
                for f in &levels[i] {
                    if !matches!(f.ty, T::Arrow(..)) { continue; }
                    for x in &levels[c - i] {
                        steps += 1;
                        if steps > o.budget { stop = Stop::Budget; break 'cost; }
                        if steps % 64 == 0 && cancelled() { stop = Stop::Cancelled; break 'cost; }
                        if let Some(t) = apply(f, x) { next.push(t); }
                    }
                }
            }
            next.sort_by(|a, b| a.text.cmp(&b.text));
            levels.push(next);
        }
        if cancelled() { stop = Stop::Cancelled; break; }
        let mut fits: Vec<&Term> = levels[c].iter()
            .filter(|t| t.needs.is_subset(&o.abilities) && unify(&t.ty, &goal, &mut Subst::new()))
            .collect();
        fits.sort_by(|a, b| a.text.cmp(&b.text));
        for t in fits {
            if cancelled() { stop = Stop::Cancelled; break 'cost; }
            rechecked += 1;
            files.last_mut().unwrap().1 = format!("{}{probe} u = {}\n", sig(goal_text), t.text);
            if checked(files).is_ok() {
                found.push((c, t.text.clone()));
                if found.len() >= o.limit { stop = Stop::Limit; break 'cost; }
            }
        }
    }
    files.pop();
    Ok((found, stop, steps, rechecked))
}
