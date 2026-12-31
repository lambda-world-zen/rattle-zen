// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Dependency invalidation between two definition graphs (ported from tools/gaucho-invalidate).
// invalidate BEFORE AFTER. Each snapshot has one row per definition:
// stable-key local-sha256 [resolved-callee-key ...] in call order.
// Keys identify slots across revisions, independent of display aliases.
// A missing target is allowed so incomplete edits still invalidate old users.
use std::collections::{BTreeMap, HashMap};

#[derive(PartialEq, Eq)]
pub struct Definition<'a> {
    pub fingerprint: &'a str,
    pub calls: Vec<&'a str>,
}
pub type Graph<'a> = BTreeMap<&'a str, Definition<'a>>;

pub fn parse(text: &str) -> Result<Graph<'_>, String> {
    let mut graph = Graph::new();
    for (i, line) in text.lines().enumerate() {
        let mut fields = line.split_whitespace();
        let Some(key) = fields.next() else { continue };
        let fingerprint = fields.next().unwrap_or_default();
        if fingerprint.len() != 64
            || !fingerprint
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(format!("invalid fingerprint on line {}", i + 1));
        }
        let def = Definition {
            fingerprint,
            calls: fields.collect(),
        };
        if graph.insert(key, def).is_some() {
            return Err(format!("duplicate key {key}"));
        }
    }
    Ok(graph)
}

pub fn affected<'a>(before: &Graph<'a>, after: &Graph<'a>) -> BTreeMap<&'a str, &'static str> {
    // Include old edges to reach users of deleted definitions and new edges
    // to reach users whose formerly missing definitions have appeared.
    let mut callers: HashMap<&str, Vec<&str>> = HashMap::new();
    for (&key, def) in before.iter().chain(after) {
        for &callee in &def.calls {
            callers.entry(callee).or_default().push(key);
        }
    }
    let mut result = BTreeMap::new();
    for (&key, old) in before {
        match after.get(key) {
            None => {
                result.insert(key, "removed");
            }
            Some(new) if old != new => {
                result.insert(key, "changed");
            }
            _ => {}
        }
    }
    for &key in after.keys() {
        if !before.contains_key(key) {
            result.insert(key, "added");
        }
    }
    // Mark all direct edits before propagation so a cycle cannot hide one.
    let mut pending: Vec<_> = result.keys().copied().collect();
    while let Some(key) = pending.pop() {
        if let Some(users) = callers.get(key) {
            for &user in users {
                if let std::collections::btree_map::Entry::Vacant(slot) = result.entry(user) {
                    slot.insert("caller");
                    pending.push(user);
                }
            }
        }
    }
    result
}
