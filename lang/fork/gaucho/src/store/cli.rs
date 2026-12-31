// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

// Test driver for the store module, assembled by check.sh beside the crate's passes. Same commands,
// output and refusal words as the standalone tools it replaces:
//   store git list REPO COMMIT TREE | git cat REPO COMMIT TREE PATH     (tools/gaucho-git)
//   store lock STORE IMPORTS | verify STORE IMPORTS LOCK                (tools/gaucho-imports)
//   store invalidate BEFORE AFTER                                       (tools/gaucho-invalidate)
//   store data FILE ROOT | FILE --ctor NAME | --decode DIR P | --merge DIR P... (tools/gaucho-data-id)
//   store index [--concrete] PRELUDE FILE TYPE... | index --search ...   (tools/gaucho-type-index)
//   store calls STORE IMPORTS LOCK [--names NAMES] PRELUDE FILE.gh     (tools/gaucho-versions calls)
#![allow(dead_code)]
mod bindings;
mod capture;
mod check;
mod identity;
mod linked;
mod matrix;
mod resolve;
mod store;
mod syntax;

use std::io::Write;
use std::path::Path;

fn read(p: &str) -> Result<String, String> {
    std::fs::read_to_string(p).map_err(|e| e.to_string())
}

fn git(a: &[String]) -> Result<(), String> {
    if a.len() < 4 {
        return Err("usage: gaucho-git list REPO COMMIT TREE | cat REPO COMMIT TREE PATH".into());
    }
    let mut p = store::git::Pinned::open(&a[1], &a[2], &a[3])?;
    match (a[0].as_str(), a.len()) {
        ("list", 4) => {
            let files = p.sources()?;
            for (id, path, bytes) in &files {
                println!("{id} {} {path}", bytes.len());
            }
            eprintln!("commit {} tree {}: {} Gaucho sources verified", p.commit, p.tree, files.len());
            Ok(())
        }
        ("cat", 5) => std::io::stdout().write_all(&p.source(&a[4])?).map_err(|_| "cannot write output".into()),
        _ => Err("usage: gaucho-git list REPO COMMIT TREE | cat REPO COMMIT TREE PATH".into()),
    }
}

fn data(a: &[String]) -> Result<(), String> {
    let out = match a {
        [flag, dir, rest @ ..] if flag == "--merge" && !rest.is_empty() => store::data::merge(Path::new(dir), rest)?.into_bytes(),
        [flag, dir, prefix] if flag == "--decode" => store::data::decode(Path::new(dir), prefix)?.into_bytes(),
        [path, flag, name] if flag == "--ctor" => store::data::constructor(&store::data::load(&read(path)?)?, name)?,
        [path, root] => store::data::encode(&store::data::load(&read(path)?)?, root)?,
        _ => return Err("usage: data-id FILE.gh (ROOT | --ctor NAME) or data-id --decode STORE PREFIX or data-id --merge STORE PREFIX...".into()),
    };
    std::io::stdout().write_all(&out).map_err(|e| e.to_string())
}

// [--concrete] PRELUDE FILE.gh 'TYPE' ... prints one sorted row per query.
// Only explicit signatures and class methods are indexed.
// --search [--cost N] [--limit N] [--budget N] [--cancel FILE] [--abilities A,B]
//   PRELUDE FILE.gh SCOPE GOAL: expressions of type GOAL built only from the
//   comma-separated SCOPE names, smallest first, each rechecked by Gaucho.
fn search_main(mut rest: Vec<String>) -> Result<(), String> {
    use store::index::{index, checked, search, Signature};
    let mut o = search::Options { cost: 5, limit: 5, budget: 1_000_000, cancel: None, abilities: std::collections::BTreeSet::new() };
    while rest.first().is_some_and(|a| a.starts_with("--")) {
        let flag = rest.remove(0);
        if rest.is_empty() { return Err(format!("{flag} needs a value")); }
        let v = rest.remove(0);
        let num = |v: &str| v.parse::<usize>().map_err(|_| format!("{flag} needs a number, not '{v}'"));
        match flag.as_str() {
            "--cost" => o.cost = num(&v)?,
            "--limit" => o.limit = num(&v)?.max(1),
            "--budget" => o.budget = num(&v)?,
            "--cancel" => o.cancel = Some(v),
            "--abilities" => o.abilities = v.split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect(),
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    let [prelude, file, scope, goal] = rest.as_slice() else {
        return Err("expected --search [options] PRELUDE FILE.gh SCOPE GOAL".into());
    };
    let mut files = Vec::new();
    for (i, path) in [prelude, file].iter().enumerate() {
        let src = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        files.push((path.to_string(), src, i == 0));
    }
    let groups = index(&checked(&files)?);
    let names = groups.iter().flat_map(|(s, ns)| ns.iter().map(move |n| (n.clone(), s))).collect();
    let scope: Vec<String> = scope.split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect();
    let key = Signature::query(goal)?;
    let (found, stop, steps, rechecked) = search::search(&names, &mut files, &scope, goal, &key, &o)?;
    for (c, e) in &found { println!("{c} {e}"); }
    let summary = format!("{} found, {rechecked} rechecked by Gaucho, {steps} steps", found.len());
    match stop {
        search::Stop::Done => { eprintln!("searched every expression up to cost {}: {summary}", o.cost); Ok(()) }
        search::Stop::Limit => { eprintln!("stopped at the limit of {}: {summary}", o.limit); Ok(()) }
        search::Stop::Budget => { eprintln!("stopped: step budget of {} spent: {summary}", o.budget); std::process::exit(3) }
        search::Stop::Cancelled => { eprintln!("stopped: cancelled: {summary}"); std::process::exit(3) }
    }
}

fn type_index(a: &[String]) -> Result<(), String> {
    use store::index::{concrete, index, checked, Signature};
    let mut args = a.iter().cloned().peekable();
    if args.next_if(|a| a == "--search").is_some() { return search_main(args.collect()); }
    let instantiate = args.next_if(|a| a == "--concrete").is_some();
    let args: Vec<_> = args.collect();
    if args.len() < 3 {
        return Err("expected [--concrete] PRELUDE FILE.gh TYPE ...".into());
    }
    let mut files = Vec::new();
    for (i, path) in args[..2].iter().enumerate() {
        let src = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        files.push((path.clone(), src, i == 0));
    }
    let groups = index(&checked(&files)?);
    let mut rows = Vec::new();
    for input in &args[2..] {
        let key = Signature::query(input)?;
        let hits = if instantiate {
            concrete(&groups, &mut files, &key, input)?
        } else {
            groups
                .get(&key)
                .into_iter()
                .flatten()
                .map(String::as_str)
                .collect()
        };
        rows.push(hits.into_iter().collect::<Vec<_>>().join(" "));
    }
    println!("{}", rows.join("\n"));
    Ok(())
}

fn calls(a: &[String]) -> Result<(), String> {
    let (names, rest): (Option<&String>, Vec<&String>) = match a.iter().position(|x| x == "--names") {
        Some(i) if i + 1 < a.len() => (Some(&a[i + 1]), a.iter().enumerate().filter(|(k, _)| *k != i && *k != i + 1).map(|(_, x)| x).collect()),
        _ => (None, a.iter().collect()),
    };
    let [store, aliases, lock, prelude, file] = rest.as_slice() else {
        return Err("usage: calls STORE IMPORTS LOCK [--names NAMES] PRELUDE FILE.gh".into());
    };
    for s in resolve::check(store, aliases, lock, names, prelude, file)? {
        println!("{s}");
    }
    println!("checked");
    Ok(())
}

fn run(a: &[String]) -> Result<(), String> {
    match a.first().map(|s| s.as_str()) {
        Some("git") => git(&a[1..]).map_err(|e| format!("gaucho-git: {e}")),
        Some("lock") if a.len() == 3 => {
            let i = store::lock::imports(&a[2], &read(&a[2])?)?;
            print!("{}", store::lock::lock(Path::new(&a[1]), &i)?);
            Ok(())
        }
        Some("verify") if a.len() == 4 => {
            let i = store::lock::imports(&a[2], &read(&a[2])?)?;
            store::lock::verify(Path::new(&a[1]), &i, &a[3], &read(&a[3])?)?;
            println!("lock holds: {} imports verified", i.len());
            Ok(())
        }
        Some("invalidate") if a.len() == 3 => {
            let (old, new) = (read(&a[1])?, read(&a[2])?);
            let (b, f) = (store::invalidate::parse(&old)?, store::invalidate::parse(&new)?);
            for (key, reason) in store::invalidate::affected(&b, &f) {
                println!("{reason} {key}");
            }
            Ok(())
        }
        Some("data") => data(&a[1..]),
        Some("calls") => calls(&a[1..]),
        Some("index") => type_index(&a[1..]),
        _ => Err("usage: store git|lock|verify|invalidate|data|calls|index ...".into()),
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&a) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
