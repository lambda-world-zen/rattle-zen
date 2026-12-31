// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Fills for typed holes. The checker reports each hole's expected type, the abilities its place grants,
//! its locals and the names that fit; this module asks the type index's bounded search for expressions of
//! that type, smallest first, built only from names in scope: the fitting names that place may call, the
//! program's own globals, showNat, the hole's closed locals and, where Console is granted, print. Every
//! expression is then put where the hole stands, the other holes held by typed stand-ins, and offered only
//! when Gaucho checks the whole program clean. An impossible type ends with no fill; a step budget or a
//! cancel file stops the search and keeps what was already rechecked.

use crate::check::{self, HoleReport};
use crate::syntax::modules::{View, STAND_IN};
use crate::store::index::{checked, index, search as find, Signature};
use std::collections::{BTreeMap, BTreeSet};

pub use find::{Options, Stop};

/// What the search found for one hole.
pub struct Fills {
    pub key: usize,
    /// Expressions with their cost, each rechecked in place.
    pub fills: Vec<(usize, String)>,
    /// One line on how the search ended, or why it did not run.
    pub note: String,
    /// Some when the search was stopped by the budget or the cancel file.
    pub stopped: Option<Stop>,
}

/// The fills of every hole in `files`, in hole order; None when no file outside the library has a hole.
pub fn fills(files: &[(String, String, bool)], o: &Options) -> Option<Vec<Fills>> {
    check::hole_state(files).map(|state| fills_in(&state, files, o, None))
}

/// The fills of the one hole that starts at LINE:COL (1-based, as the checker counts) of file number `file`,
/// searching no other.
pub fn fills_at(files: &[(String, String, bool)], o: &Options, file: usize, line: u32, col: u32) -> Option<Fills> {
    let state = check::hole_state(files)?;
    let k = state.holes.iter().position(|h| h.line == line && h.col == col && h.file as usize == file)?;
    fills_in(&state, files, o, Some(k)).into_iter().find(|f| f.key == k)
}

fn fills_in(state: &check::HoleState, files: &[(String, String, bool)], o: &Options, only: Option<usize>) -> Vec<Fills> {
    let pre = state.prefix.clone();
    let mut out = Vec::new();
    // The sources the search reads: each hole a call of its typed stand-in, every stand-in declared in one
    // more file of the program.
    let mut probes = String::new();
    for r in &state.reports {
        let arrow = match &r.ability {
            Some(a) => format!("->{{{a}}}"),
            None => String::from("->"),
        };
        // A hole whose type is still open stands in at any type.
        let ty = if r.closed { r.ty.clone() } else { String::from("a") };
        probes.push_str(&format!("{pre}{}Fill : Unit {arrow} ({ty})\n{pre}{}Fill u = {pre}{}Fill u\n", r.key, r.key, r.key));
        for (i, (_, t)) in r.locals.iter().enumerate() {
            if closed_type(t) {
                probes.push_str(&format!("{pre}{}L{i} : ({t})\n{pre}{}L{i} = {pre}{}L{i}\n", r.key, r.key, r.key));
            }
        }
    }
    // print, which the index does not hold, at the two types it prints; 0 and 1 only when names fill nothing.
    probes.push_str(&format!("{pre}PrintN : Nat ->{{Console}} Unit\n{pre}PrintN x = print x\n{pre}PrintT : Text ->{{Console}} Unit\n{pre}PrintT x = print x\n"));
    for n in 0..2 {
        probes.push_str(&format!("{pre}Nat{n} : Nat\n{pre}Nat{n} = {n}\n"));
    }
    let mut base: Vec<(String, String, bool)> = Vec::new();
    for (path, text, is_std) in &state.renamed {
        let mut t = text.clone();
        if !*is_std {
            for h in 0..state.holes.len() {
                t = replace_word(&t, &format!("{pre}{h}"), &format!("({pre}{h}Fill ())"));
            }
        }
        base.push((path.clone(), t, *is_std));
    }
    base.push((String::from(STAND_IN), probes, false));
    let all_closed = state.stopped.is_none() && state.reports.len() == state.holes.len();
    let names = if all_closed { checked(&base).ok().map(|c| index(&c)) } else { None };
    for k in 0..state.holes.len() {
        if only.is_some_and(|o| o != k) {
            continue;
        }
        let Some(r) = state.reports.iter().find(|r| r.key == k) else {
            out.push(Fills { key: k, fills: Vec::new(), note: String::from("no search: checking stopped before this hole"), stopped: None });
            continue;
        };
        let note = if !r.closed {
            Some("no search: the expected type still has unknowns or type parameters")
        } else if !r.given.is_empty() {
            Some("no search: the expected type carries class constraints")
        } else if !all_closed {
            Some("no search: the rest of the program must check first")
        } else if names.is_none() {
            Some("no search: the stand-ins for the holes did not check")
        } else {
            None
        };
        if let Some(n) = note {
            out.push(Fills { key: k, fills: Vec::new(), note: n.to_string(), stopped: None });
            continue;
        }
        let groups = names.as_ref().unwrap();
        let view = View::of(&base, state.holes[k].file as usize, check::block_main);
        out.push(one(&state.renamed, &base, files, groups, r, &pre, &view, o));
        if out.last().unwrap().stopped.is_some() {
            break;
        }
    }
    out
}

fn one(
    renamed: &[(String, String, bool)],
    base: &[(String, String, bool)],
    files: &[(String, String, bool)],
    groups: &crate::store::index::Index,
    r: &HoleReport,
    pre: &str,
    view: &Option<View>,
    o: &Options,
) -> Fills {
    let k = r.key;
    let names: BTreeMap<String, &Signature> = groups.iter().flat_map(|(s, ns)| ns.iter().map(move |n| (n.clone(), s))).collect();
    let granted: BTreeSet<String> = r.ability.as_deref().unwrap_or("").split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect();
    // Names the place may call: fits the checker did not refuse, and the program's own globals.
    let mut globals = BTreeSet::new();
    let mut scope: Vec<String> = r.fits.iter().filter(|f| f.origin != 0 && f.refused.is_none()).map(|f| f.name.clone()).collect();
    if let Some(v) = view {
        // Only what the hole's own file declares or imports, or the library: never a name it would have to import.
        scope.retain(|n| v.value(n).is_some());
        for (written, full) in v.values() {
            if names.contains_key(&full) {
                globals.insert(written);
                if Some(&full) != r.inside.as_ref() && full != "main" && !scope.contains(&full) {
                    scope.push(full);
                }
            }
        }
    }
    for (_, text, is_std) in files {
        if *is_std || view.is_some() {
            continue;
        }
        for g in here_globals(text) {
            globals.insert(g.clone());
            if Some(&g) != r.inside.as_ref() && g != "main" && !scope.contains(&g) {
                scope.push(g);
            }
        }
    }
    if !scope.iter().any(|s| s == "showNat") {
        scope.push(String::from("showNat"));
    }
    scope.retain(|n| n == "showNat" || names.contains_key(n));
    let mut back: Vec<(String, String)> = Vec::new();
    for (i, (n, t)) in r.locals.iter().enumerate() {
        if closed_type(t) {
            back.push((format!("{pre}{k}L{i}"), n.clone()));
        }
    }
    let locals = back.len();
    if granted.contains("Console") {
        back.push((format!("{pre}PrintN"), String::from("print")));
        back.push((format!("{pre}PrintT"), String::from("print")));
    }
    scope.extend(back.iter().map(|(s, _)| s.clone()));
    let key = match Signature::query(&r.ty) {
        Ok(key) => key,
        Err(e) => return Fills { key: k, fills: Vec::new(), note: format!("no search: {e}"), stopped: None },
    };
    let opts = Options { cost: o.cost, limit: o.limit.saturating_mul(4).max(o.limit), budget: o.budget, cancel: o.cancel.clone(), abilities: granted };
    let mut work = base.to_vec();
    let mut run = |scope: &[String]| find::search(&names, &mut work, scope, &r.ty, &key, &opts);
    let mut got = run(&scope);
    let mut numbers = false;
    if matches!(&got, Ok((f, Stop::Done, _, _)) if f.is_empty()) {
        let mut more = scope.clone();
        for n in 0..2 {
            more.push(format!("{pre}Nat{n}"));
            back.push((format!("{pre}Nat{n}"), n.to_string()));
        }
        got = run(&more);
        numbers = true;
    }
    let (found, stop, steps, rechecked) = match got {
        Ok(x) => x,
        Err(e) => return Fills { key: k, fills: Vec::new(), note: format!("no search: {e}"), stopped: None },
    };
    let searched = found.len();
    // Back from stand-ins to what they stand for; at equal cost, prefer a local, then more distinct program definitions.
    let mut cands: Vec<(usize, bool, usize, String)> = Vec::new();
    for (c, e) in found {
        let mut e2 = e.clone();
        let mut local = false;
        for (stub, name) in &back {
            let r2 = replace_word(&e2, stub, name);
            if r2 != e2 && stub.starts_with(&format!("{pre}{k}L")) {
                local = true;
            }
            e2 = r2;
        }
        if let Some(v) = view {
            e2 = v.written(&e2);
        }
        let used = globals.iter().filter(|g| replace_word(&e2, g, "") != e2).count();
        cands.push((c, local, used, e2));
    }
    cands.sort_by(|a, b| (a.0, !a.1, b.2, &a.3).cmp(&(b.0, !b.1, a.2, &b.3)));
    // Each expression where the hole stands, other holes still on their stand-ins: kept only if Gaucho
    // checks the program clean.
    let site = format!("({pre}{k}Fill ())");
    let mut fills = Vec::new();
    let mut stopped = match stop {
        Stop::Budget | Stop::Cancelled => Some(stop),
        _ => None,
    };
    let mut placed_checks = 0usize;
    for (c, _, _, e) in &cands {
        if fills.len() >= o.limit {
            break;
        }
        if o.cancel.as_ref().is_some_and(|p| std::path::Path::new(p).exists()) {
            stopped = Some(Stop::Cancelled);
            break;
        }
        let mut srcs = base.to_vec();
        let mut hit = false;
        for (i, (_, text, is_std)) in srcs.iter_mut().enumerate() {
            if !*is_std && i < renamed.len() && text.contains(&site) {
                *text = text.replacen(&site, &format!("({e})"), 1);
                hit = true;
            }
        }
        placed_checks += 1;
        if hit && check::check_sources(&srcs).is_ok() {
            fills.push((*c, e.clone()));
        }
    }
    let summary = format!("{searched} found, {rechecked} rechecked by Gaucho, {steps} steps; {} of {placed_checks} kept in place", fills.len());
    let with = if numbers { ", with the numbers 0 and 1" } else { "" };
    let note = match &stopped {
        Some(Stop::Cancelled) => format!("stopped: cancelled: {summary}"),
        Some(_) => format!("stopped: step budget of {} spent: {summary}", o.budget),
        None if fills.is_empty() => format!("no expression of this type up to cost {}: {summary}{with}", o.cost),
        None => format!("searched up to cost {}: {summary}, {locals} local(s) in the search{with}", o.cost),
    };
    Fills { key: k, fills, note, stopped }
}

/// Search only on an explicit check. Builds and candidate checks keep the plain refusal.
pub fn check_sources(files: &[(String, String, bool)]) -> Result<check::Checker, (check::Refused, Vec<String>)> {
    let o = Options { cost: 5, limit: 5, budget: 1_000_000, cancel: None, abilities: Default::default() };
    check::check_with_report(files, |state, names| render(files, &o, state, names).0)
}

/// The hole reports with their fills and whether a stop cut the search.
pub fn report(files: &[(String, String, bool)], o: &Options) -> Option<(String, bool)> {
    let state = check::hole_state(files)?;
    let names: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
    Some(render(files, o, state, &names))
}

/// The reports without a search, for an editor's diagnostics.
pub fn check_reported(files: &[(String, String, bool)]) -> Result<check::Checker, (check::Refused, Vec<String>)> {
    check::check_with_report(files, |mut state, names| {
        as_written(&mut state);
        check::holes_message(&state.holes, &state.reports, names, state.stopped)
    })
}

/// In a program of several files, each report in the words of the hole's own file: the names that fit are those
/// it can use, under the names it imported them by.
fn as_written(state: &mut check::HoleState) {
    for r in &mut state.reports {
        let Some(v) = View::of(&state.renamed, state.holes[r.key].file as usize, check::block_main) else {
            continue;
        };
        r.fits.retain(|f| f.origin == 0 || v.value(&f.name).is_some());
        for f in &mut r.fits {
            f.name = v.written(&f.name);
            f.ty = v.written(&f.ty);
        }
        r.ty = v.written(&r.ty);
        for (n, t) in &mut r.locals {
            *n = v.written(n);
            *t = v.written(t);
        }
        for g in &mut r.given {
            *g = v.written(g);
        }
        r.inside = r.inside.as_ref().map(|n| v.written(n));
    }
}

fn render(files: &[(String, String, bool)], o: &Options, mut state: check::HoleState, names: &[String]) -> (String, bool) {
    let all = fills_in(&state, files, o, None);
    as_written(&mut state);
    let message = check::holes_message(&state.holes, &state.reports, names, None);
    let mut lines: Vec<String> = Vec::new();
    let mut hole = 0usize;
    let mut cut = false;
    let starts: Vec<String> = state.holes.iter().map(|h| format!("{}:{}:{}: ", names[h.file as usize], h.line, h.col)).collect();
    let flush = |lines: &mut Vec<String>, k: usize| {
        if let Some(f) = all.iter().find(|f| f.key == k) {
            for (_, e) in &f.fills {
                lines.push(format!("  fill  {e}"));
            }
            lines.push(format!("  ({})", f.note));
        } else {
            lines.push(String::from("  (no search: an earlier search was stopped)"));
        }
    };
    for (i, l) in message.lines().enumerate() {
        if i > 0 && hole < starts.len() && l.starts_with(&starts[hole]) {
            if hole > 0 {
                flush(&mut lines, hole - 1);
            }
            hole += 1;
        }
        lines.push(l.to_string());
    }
    if hole > 0 {
        flush(&mut lines, hole - 1);
    }
    for f in &all {
        cut |= f.stopped.is_some();
    }
    if let Some(s) = state.stopped {
        lines.push(s);
    }
    (lines.join("\n"), cut)
}

/// Replace whole-word uses of `word`.
fn replace_word(s: &str, word: &str, with: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find(word) {
        let after = rest[i + word.len()..].chars().next();
        let whole = !matches!(after, Some(c) if c.is_ascii_alphanumeric() || c == '_' || c == '\'');
        out.push_str(&rest[..i]);
        out.push_str(if whole { with } else { word });
        rest = &rest[i + word.len()..];
    }
    out.push_str(rest);
    out
}

/// A type with no unknowns and no type parameters: every name in it is a constructor.
fn closed_type(t: &str) -> bool {
    !t.contains("not yet known")
        && t.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '\'')).filter(|w| !w.is_empty()).all(|w| w.chars().next().unwrap().is_ascii_uppercase())
}

/// Names given a signature at the start of a line.
fn here_globals(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for l in text.lines() {
        if let Some((n, _)) = l.split_once(" :") {
            if !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '\'') && n.chars().next().unwrap().is_ascii_lowercase() {
                out.push(n.to_string());
            }
        }
    }
    out
}
