// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! The type index over one checked namespace (ported from tools/gaucho-type-index): explicit signatures
//! and class methods grouped by their type with variables numbered by first use, so renamed type
//! parameters land in one group while abilities and class constraints tell groups apart. A concrete
//! lookup instantiates each generic group and has Gaucho itself recheck every candidate; `search`
//! builds expressions from a scope, smallest first. Class and data names identify declarations within
//! this unit only.

pub mod search;

use std::collections::{BTreeMap, BTreeSet};
use crate::syntax::{self, Decl, Program, Scheme, TySyn};
use crate::{capture, check};

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub enum Type {
    Con(String),
    Var(usize),
    App(Box<Type>, Box<Type>),
    Arrow(Box<Type>, BTreeSet<String>, Box<Type>),
}

impl Type {
    pub fn ground(&self) -> bool {
        match self {
            Self::Var(_) => false,
            Self::Con(_) => true,
            Self::App(a, b) | Self::Arrow(a, _, b) => a.ground() && b.ground(),
        }
    }

    // Bind a constructor variable to the entire application prefix, e.g.
    // f a against Result Text Nat binds f to Result Text and a to Nat.
    pub fn fits<'a>(&self, goal: &'a Type, vars: &mut BTreeMap<usize, &'a Type>) -> bool {
        match (self, goal) {
            (Self::Var(i), _) => *vars.entry(*i).or_insert(goal) == goal,
            (Self::Con(a), Self::Con(b)) => a == b,
            (Self::App(f, x), Self::App(g, y)) => f.fits(g, vars) && x.fits(y, vars),
            (Self::Arrow(a, r, b), Self::Arrow(x, s, y)) => {
                r == s && a.fits(x, vars) && b.fits(y, vars)
            }
            _ => false,
        }
    }
}

#[derive(Default)]
struct Variables(BTreeMap<String, usize>);

impl Variables {
    fn variable(&mut self, name: &str) -> Type {
        let next = self.0.len();
        Type::Var(*self.0.entry(name.into()).or_insert(next))
    }

    fn ty(&mut self, program: &Program, id: usize) -> Type {
        match &program.types[id].0 {
            TySyn::Con(name) => Type::Con(name.clone()),
            TySyn::Var(name) => self.variable(name),
            TySyn::App(f, x) => Type::App(self.ty(program, *f).into(), self.ty(program, *x).into()),
            TySyn::Fun(a, b, abilities) => Type::Arrow(
                self.ty(program, *a).into(),
                abilities
                    .iter()
                    .flat_map(|s| s.split(','))
                    .map(|s| s.trim().to_owned())
                    .collect(),
                self.ty(program, *b).into(),
            ),
        }
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub struct Signature {
    pub dictionaries: Vec<(String, Vec<Type>)>,
    pub ty: Type,
}

impl Signature {
    fn new(p: &Program, s: &Scheme, owner: Option<(&str, &[(String, usize)])>) -> Self {
        let mut vars = Variables::default();
        let mut dictionaries = Vec::new();
        // Class methods implicitly need the enclosing dictionary first.
        if let Some((class, params)) = owner {
            dictionaries.push((
                class.to_owned(),
                params.iter().map(|(n, _)| vars.variable(n)).collect(),
            ));
        }
        for c in &s.given {
            dictionaries.push((
                c.class.clone(),
                c.args.iter().map(|&i| vars.ty(p, i)).collect(),
            ));
        }
        Self {
            dictionaries,
            ty: vars.ty(p, s.ty),
        }
    }

    pub fn query(input: &str) -> Result<Self, String> {
        let p = syntax::parse(&format!("query : {input}\n")).map_err(|r| r.message)?;
        match p.decls.as_slice() {
            [Decl::Sig(_, s, _)] => Ok(Self::new(&p, s, None)),
            _ => Err("expected one signature".into()),
        }
    }
}

pub type Index = BTreeMap<Signature, BTreeSet<String>>;

pub fn index(checked: &check::Checker) -> Index {
    let p = &checked.unit.src;
    let mut groups = Index::new();
    for d in &p.decls {
        match d {
            Decl::Sig(n, s, _) => {
                groups
                    .entry(Signature::new(p, s, None))
                    .or_default()
                    .insert(n.clone());
            }
            Decl::Class(class, params, _, methods, _) => {
                for m in methods {
                    let key = Signature::new(p, &m.scheme, Some((class, params)));
                    groups.entry(key).or_default().insert(m.name.clone());
                }
            }
            _ => {}
        }
    }
    groups
}

pub type Source = (String, String, bool);

pub fn checked(files: &[Source]) -> Result<check::Checker, String> {
    let unit = check::check_sources(files)
        .map_err(|(r, files)| format!("{}: {}", check::place(r.loc, &files), r.message))?;
    capture::check(&unit.unit.src).map_err(|r| r.message)?;
    Ok(unit)
}

// Reuse the indexed source snapshot. A typed alias makes Gaucho solve
// every dictionary, including constraints absent from the arrow itself.
pub fn concrete<'a>(
    groups: &'a Index,
    files: &mut Vec<Source>,
    key: &Signature,
    input: &str,
) -> Result<BTreeSet<&'a str>, String> {
    if !key.dictionaries.is_empty() || !key.ty.ground() || input.contains(['\n', '\r']) {
        return Err("expected one concrete type without constraints".into());
    }
    let mut probe = String::from("lookupProbe");
    while files.iter().any(|(_, src, _)| src.contains(&probe)) {
        probe.push('x');
    }
    // Validate the goal even when there are no structural matches.
    files.push((
        "lookup.gh".into(),
        format!("{probe} : ({input}) -> ({input})\n{probe} x = x\n"),
        false,
    ));
    checked(files)?;
    let mut hits = BTreeSet::new();
    for (sig, names) in groups {
        if !sig.ty.fits(&key.ty, &mut BTreeMap::new()) {
            continue;
        }
        for name in names {
            files.last_mut().unwrap().1 = format!("{probe} : {input}\n{probe} = {name}\n");
            if checked(files).is_ok() {
                hits.insert(name.as_str());
            }
        }
    }
    files.pop();
    Ok(hits)
}

