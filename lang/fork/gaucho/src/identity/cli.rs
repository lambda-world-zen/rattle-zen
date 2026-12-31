// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

// Test driver for the identity module, assembled by check.sh beside the crate's passes:
//   identity encode FILE.gh [ROOT]   canonical bytes of ROOT (default main)
//   identity data FILE.gh TYPE       canonical data bytes of TYPE
//   identity list FILE.gh            id and name of every definition reachable from main
//   identity put DIR < bytes         store, print the full id
//   identity get DIR PREFIX          verified bytes of the one object starting with PREFIX
//   identity sha < bytes             hex SHA-256
#![allow(dead_code)]
mod bindings;
mod check;
mod identity;
mod linked;
mod matrix;
mod syntax;

use std::io::{Read, Write};

fn checked(path: &str) -> Result<check::Checker, String> {
    check::check_files(&[(path.to_string(), false)]).map_err(|(r, _)| r.message)
}

fn stdin() -> Result<Vec<u8>, String> {
    let mut b = Vec::new();
    std::io::stdin().read_to_end(&mut b).map_err(|e| e.to_string())?;
    Ok(b)
}

fn run() -> Result<(), String> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = a.iter().map(|s| s.as_str()).collect();
    let mut out = std::io::stdout();
    let w = |o: &mut std::io::Stdout, b: &[u8]| o.write_all(b).map_err(|e| e.to_string());
    match a.as_slice() {
        ["encode", f] => w(&mut out, &identity::identify_one(&mut checked(f)?, "main")?.bytes),
        ["encode", f, root] => w(&mut out, &identity::identify_one(&mut checked(f)?, root)?.bytes),
        ["data", f, ty] => w(&mut out, &identity::identify_data(&checked(f)?, ty)?.bytes),
        ["list", f] => {
            for x in identity::identify(&mut checked(f)?)? {
                println!("{} {}", x.id, x.name);
            }
            Ok(())
        }
        ["put", dir] => {
            println!("{}", identity::store::put(std::path::Path::new(dir), &stdin()?).map_err(|r| r.to_string())?);
            Ok(())
        }
        ["get", dir, prefix] => w(&mut out, &identity::fetch(std::path::Path::new(dir), prefix)?.1),
        ["sha"] => {
            println!("{}", identity::sha256::hex(&identity::sha256::digest(&stdin()?)));
            Ok(())
        }
        _ => Err("usage: identity encode|data|list|put|get|sha ...".into()),
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
