// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

// The fill search on its own, for search/check.sh: the compiler's modules as they are, with search as one
// more module, until the command carries it.
//   fill [--cost N] [--limit N] [--budget N] [--cancel FILE] LIBRARY... FILE.gh
// checks FILE.gh with the modules it imports and prints every hole's report and its fills. Exit 0 without holes, 2 with holes, 3 when a step budget or the
// cancel file stopped a search, 1 on an error.

#![allow(dead_code)]
mod bindings;
mod capture;
mod check;
mod identity;
mod linked;
mod matrix;
mod resolve;
mod search;
mod store;
mod syntax;

fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let mut o = search::Options { cost: 5, limit: 5, budget: 1_000_000, cancel: None, abilities: Default::default() };
    while a.first().is_some_and(|x| x.starts_with("--")) {
        let flag = a.remove(0);
        if a.is_empty() {
            eprintln!("{flag} needs a value");
            std::process::exit(1);
        }
        let v = a.remove(0);
        let num = || v.parse::<usize>().unwrap_or_else(|_| { eprintln!("{flag} needs a number, not '{v}'"); std::process::exit(1) });
        match flag.as_str() {
            "--cost" => o.cost = num(),
            "--limit" => o.limit = num().max(1),
            "--budget" => o.budget = num(),
            "--cancel" => o.cancel = Some(v.clone()),
            _ => { eprintln!("unknown option {flag}"); std::process::exit(1) }
        }
    }
    if a.len() < 2 {
        eprintln!("usage: fill [--cost N] [--limit N] [--budget N] [--cancel FILE] LIBRARY... FILE.gh");
        std::process::exit(1);
    }
    let mut files = Vec::new();
    let read = |p: &str| std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"));
    let program = a.pop().unwrap();
    let or_stop = |r: Result<String, String>| r.unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(1) });
    for p in &a {
        let name = std::path::Path::new(p).file_name().unwrap().to_string_lossy().into_owned();
        files.push((name, or_stop(read(p)), true));
    }
    // The modules the program imports, from its own folder, before it.
    match syntax::modules::load(&program, or_stop(read(&program)), files.len() as u16, read) {
        Ok(own) => files.extend(own.into_iter().map(|(n, t)| (n, t, false))),
        Err((r, own)) => {
            eprintln!("{}:{}:{}: {}", own[r.at.file as usize - files.len()].0, r.at.line, r.at.col, r.message);
            std::process::exit(1);
        }
    }
    match search::report(&files, &o) {
        None => { println!("{}: no holes", files.last().unwrap().0); }
        Some((text, cut)) => {
            println!("{text}");
            std::process::exit(if cut { 3 } else { 2 });
        }
    }
}
