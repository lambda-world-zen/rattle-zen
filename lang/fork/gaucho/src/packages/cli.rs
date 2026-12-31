// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

// Test driver for the packages module, assembled by check.sh beside the crate's passes. Same commands,
// output and refusal words as the standalone tools it replaces:
//   packages manifest lock MANIFEST | verify MANIFEST LOCK | cat MANIFEST LOCK ALIAS PATH  (tools/gaucho-manifest)
//   packages rebuild MANIFEST LOCK NEW_DIRECTORY                                         (tools/gaucho-rebuild)
//   packages check MANIFEST LOCK PRELUDE FILE.gh     a program against its dependencies' data types
//   packages package PRELUDE WORK lock|verify|check FILE.gh     gaucho package, as the kit's launcher calls it
#![allow(dead_code)]
mod bindings;
mod capture;
mod check;
mod identity;
mod linked;
mod matrix;
mod packages;
mod resolve;
mod store;
mod syntax;

use packages::{manifest, rebuild};
use std::io::Write;
use std::path::Path;

fn read(p: &str) -> Result<String, String> {
    let bytes = std::fs::read(p).map_err(|e| format!("cannot read {p}: {e}"))?;
    String::from_utf8(bytes).map_err(|_| format!("{p} is not UTF-8"))
}

fn out(bytes: &[u8]) -> Result<(), String> {
    std::io::stdout().write_all(bytes).map_err(|e| format!("write: {e}"))
}

fn manifest(a: &[String]) -> Result<(), String> {
    let a: Vec<&str> = a.iter().map(|s| s.as_str()).collect();
    match a.as_slice() {
        ["lock", m] => out(manifest::lock(Path::new(m), &manifest::parse(&read(m)?)?)?.as_bytes()),
        ["verify", m, l] => {
            let lock = read(l)?;
            let man = manifest::verify(m, &read(m)?, l, &lock)?;
            let n = lock.lines().filter(|r| r.starts_with("source ")).count();
            eprintln!("{} {}: {} dependencies, {n} sources verified against {l}", man.name, man.version, man.deps.len());
            Ok(())
        }
        ["cat", m, l, alias, path] => out(&manifest::cat(m, &read(m)?, l, &read(l)?, alias, path)?),
        _ => Err("usage: gaucho-manifest lock MANIFEST | verify MANIFEST LOCK | cat MANIFEST LOCK ALIAS PATH".into()),
    }
}

fn run(a: &[String]) -> Result<(), String> {
    match a.first().map(|s| s.as_str()) {
        Some("manifest") => manifest(&a[1..]).map_err(|e| format!("gaucho-manifest: {e}")),
        Some("rebuild") if a.len() == 4 => rebuild::rebuild(&a[1], &read(&a[1])?, &a[2], &read(&a[2])?, Path::new(&a[3])),
        Some("rebuild") => Err("usage: rebuild MANIFEST LOCK NEW_DIRECTORY".into()),
        Some("check") if a.len() == 5 => {
            let work = std::env::temp_dir();
            for s in packages::check(&a[1], &a[2], &a[3], &a[4], &work)? {
                println!("{s}");
            }
            println!("checked");
            Ok(())
        }
        Some("package") => out(packages::command::run(&a[1..])?.as_bytes()),
        _ => Err("usage: packages manifest|rebuild|check|package ...".into()),
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&a) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
