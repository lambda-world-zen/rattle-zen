// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! `gaucho package`, for the package in the current folder:
//!
//! - `lock` pins every source of its dependencies in gaucho.lock, from their local Git repositories;
//! - `verify` reads those sources again, offline, and refuses any difference from gaucho.lock;
//! - `check FILE.gh` checks a program against the locked dependencies;
//! - `source FILE.gh` checks it and prints it as one plain program, when it is one file;
//! - `write FILE.gh` checks it and writes it, with its modules, into the folder `program` of the work folder,
//!   which the launcher builds, and prints the program's name there.
//!
//! The launcher gives the library file and a private work folder, and removes the folder afterwards.

use super::manifest;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;

const PACKAGE: &str = "gaucho.toml";
const LOCK: &str = "gaucho.lock";
const USAGE: &str = "usage: gaucho package lock | verify | check FILE.gh";

fn read(path: &str, missing: &str) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => missing.to_string(),
        _ => format!("cannot read {path}: {e}"),
    })?;
    String::from_utf8(bytes).map_err(|_| format!("{path} is not UTF-8"))
}

/// Replace gaucho.lock whole: a refusal or an interrupted write leaves the previous lock as it was.
fn replace(text: &str) -> Result<(), String> {
    let next = format!("{LOCK}.{}.new", std::process::id());
    let written = fs::write(&next, text).and_then(|_| fs::rename(&next, LOCK));
    written.map_err(|e| {
        let _ = fs::remove_file(&next);
        format!("cannot write {LOCK}: {e}")
    })
}

fn summary(m: &manifest::Manifest, lock: &str, did: &str) -> String {
    let count = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let sources = lock.lines().filter(|r| r.starts_with("source ")).count();
    format!("{} {}: {}, {} {did}\n", m.name, m.version, count(m.deps.len(), "dependency", "dependencies"), count(sources, "source", "sources"))
}

/// PRELUDE WORK_DIRECTORY lock|verify|check|source|write [FILE.gh]; the text to print, or the refusal.
pub fn run(args: &[String]) -> Result<String, String> {
    let args: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let (prelude, work, action) = match args.as_slice() {
        [p, w, rest @ ..] => (*p, *w, rest),
        _ => return Err(USAGE.into()),
    };
    let package = || read(PACKAGE, "no gaucho.toml in this folder");
    let locked = || read(LOCK, "no gaucho.lock in this folder; run gaucho package lock first");
    match action {
        ["lock"] => {
            let m = manifest::parse(&package()?)?;
            let text = manifest::lock(Path::new(PACKAGE), &m)?;
            replace(&text)?;
            Ok(summary(&m, &text, &format!("locked in {LOCK}")))
        }
        ["verify"] => {
            let (text, lock) = (package()?, locked()?);
            let m = manifest::verify(PACKAGE, &text, LOCK, &lock)?;
            Ok(summary(&m, &lock, "verified"))
        }
        ["check", file] if file.ends_with(".gh") => {
            package()?;
            locked()?;
            super::check(PACKAGE, LOCK, prelude, file, Path::new(work))?;
            Ok("ok\n".into())
        }
        ["source", file] if file.ends_with(".gh") => {
            package()?;
            locked()?;
            let mut files = super::whole(PACKAGE, LOCK, prelude, file, Path::new(work))?.1;
            match (files.pop(), files.is_empty()) {
                (Some((_, text)), true) => Ok(text),
                _ => Err(format!("{file} is a program of several files; gaucho package build FILE.gh builds it")),
            }
        }
        ["write", file] if file.ends_with(".gh") => {
            package()?;
            locked()?;
            let mut files = super::whole(PACKAGE, LOCK, prelude, file, Path::new(work))?.1;
            // The program is main.gh, so the built bytes do not carry its name, unless a module is called that.
            if let Some(k) = files.len().checked_sub(1) {
                if !files[..k].iter().any(|f| f.0 == "main.gh") {
                    files[k].0 = String::from("main.gh");
                } else if let Some((_, name)) = files[k].0.rsplit_once('/') {
                    files[k].0 = name.to_string();
                }
            }
            let folder = Path::new(work).join("program");
            for (name, text) in &files {
                let to = folder.join(name);
                fs::create_dir_all(to.parent().unwrap_or(&folder)).and_then(|_| fs::write(&to, text)).map_err(|e| format!("cannot write {name}: {e}"))?;
            }
            Ok(files.pop().map_or(String::new(), |f| f.0 + "\n"))
        }
        _ => Err(USAGE.into()),
    }
}

/// The command as a program: its text on stdout, a refusal on stderr with exit code 1.
pub fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let said = run(&args).and_then(|t| std::io::stdout().write_all(t.as_bytes()).map_err(|e| format!("write: {e}")));
    if let Err(e) = said {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
