// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Gaucho packages: a declarative package file and its reproducible source lock (`manifest`), the data
//! object store rebuilt offline from that lock (`rebuild`), and a program checked against the package's
//! dependencies (`check`); `command` is `gaucho package`. No build script, hook or command is ever read or run; every source is a
//! pinned Git blob, hashed again before use.

pub mod command;
pub mod manifest;
pub mod rebuild;

use crate::store::lock;
use std::fs;
use std::path::{Path, PathBuf};

/// Check FILE against the data types of the package's dependencies, two versions side by side: the
/// lock is verified, the store rebuilt into a fresh folder under `work`, each type imported by its
/// verified hash (rebuild::imports) and the program checked by crate::resolve. The program's
/// signatures as written; the folder is removed afterwards.
pub fn check(mpath: &str, lpath: &str, prelude: &str, file: &str, work: &Path) -> Result<Vec<String>, String> {
    whole(mpath, lpath, prelude, file, work).map(|(sigs, _)| sigs)
}

/// As `check`, with the program written out as plain Gaucho files that need no package
/// (crate::resolve::whole), the program last, for the compiler to build.
pub fn whole(mpath: &str, lpath: &str, prelude: &str, file: &str, work: &Path) -> Result<(Vec<String>, Vec<(String, String)>), String> {
    let read = |p: &str| fs::read_to_string(p).map_err(|e| format!("cannot read {p}: {e}"));
    let (mtext, locked) = (read(mpath)?, read(lpath)?);
    let dir: PathBuf = work.join(format!("gaucho-package-{}", std::process::id()));
    let out = dir.join("store");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let result = (|| {
        rebuild::rebuild(mpath, &mtext, lpath, &locked, &out)?;
        let (imports, names) = rebuild::imports(&out)?;
        let objects = out.join("objects");
        let s = |p: PathBuf| p.to_string_lossy().into_owned();
        let (ipath, npath, kpath) = (s(dir.join("imports")), s(dir.join("names")), s(dir.join("imports.lock")));
        fs::write(&ipath, &imports).map_err(|e| e.to_string())?;
        fs::write(&npath, &names).map_err(|e| e.to_string())?;
        let pinned = lock::lock(&objects, &lock::imports(&ipath, &imports)?)?;
        fs::write(&kpath, pinned).map_err(|e| e.to_string())?;
        crate::resolve::whole(&s(objects), &ipath, &kpath, Some(&npath), prelude, file)
    })();
    let _ = fs::remove_dir_all(&dir);
    result
}
