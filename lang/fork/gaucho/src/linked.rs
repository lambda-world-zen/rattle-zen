// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Resolve calls after inference and pattern compilation. Each entry is one checked
//! body with a concrete dictionary tuple. Recursion points back into the table.
use crate::bindings::{resolve, Body, Ref};
use crate::check::{CDecl, Checker, Target};
use std::collections::HashMap;

pub struct Function {
    pub target: Target,
    pub dictionaries: Vec<usize>,
    pub root: usize,
    pub body: Body,
    /// Variable node -> function index. Constructors and primitives stay intrinsic.
    pub functions: HashMap<usize, usize>,
}

/// Entry zero is main. Visit globals by node number so hash iteration never
/// affects function numbering. Only global uses may carry class evidence.
pub fn link(c: &mut Checker) -> Result<Vec<Function>, String> {
    let mut defs = HashMap::new();
    for decl in &c.unit.decls {
        if let CDecl::Def(d) = decl {
            defs.insert(d.name.clone(), d.clone());
        }
    }
    let mut queue = vec![(Target::Def(String::from("main")), Vec::new())];
    let mut result = Vec::new();
    while result.len() < queue.len() {
        let (target, dictionaries) = queue[result.len()].clone();
        let mut calls = HashMap::new();
        for call in c.specialize(&target, &dictionaries)? {
            calls.insert(call.node, call);
        }
        let def = match &target {
            Target::Def(n) => defs.get(n).ok_or_else(|| format!("missing definition {n}"))?,
            Target::Method { instance, member } => c.member(*instance, *member),
        };
        let body = resolve(&c.unit.core, def)?;
        let mut nodes: Vec<usize> = body.refs.keys().copied().collect();
        nodes.sort_unstable();
        let mut functions = HashMap::new();
        for node in nodes {
            let Ref::Global(name) = &body.refs[&node] else { continue };
            let key = if let Some(call) = calls.remove(&node) {
                (call.target, call.dicts)
            } else if defs.contains_key(name) {
                (Target::Def(name.clone()), Vec::new())
            } else {
                continue;
            };
            let index = match queue.iter().position(|x| x == &key) {
                Some(i) => i,
                None => {
                    queue.push(key);
                    queue.len() - 1
                }
            };
            functions.insert(node, index);
        }
        if !calls.is_empty() {
            return Err(format!("{}: dictionary on a non-global reference", def.name));
        }
        result.push(Function { target, dictionaries, root: def.body, body, functions });
    }
    Ok(result)
}
