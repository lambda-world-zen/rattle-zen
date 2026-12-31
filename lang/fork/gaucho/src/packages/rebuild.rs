// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! A disposable data object store rebuilt offline from a verified lock (ported from tools/gaucho-rebuild).
//! Each dependency is a data-only unit; every type becomes a canonical object (crate::store::data) in
//! NEW/objects, stored by its SHA-256 (crate::identity::store), and NEW/names.tsv lists
//! `ALIAS TYPE ID CTOR...` with constructors in zero-based ordinal order. Only the pinned Git objects
//! are read, so local edits in a dependency never reach the store, and the same lock gives the same
//! bytes. A destination that already exists is refused; a failed build leaves nothing behind.

use super::manifest;
use crate::identity::store;
use crate::store::data;
use crate::syntax;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

type R<T> = Result<T, String>;

fn build(out: &Path, units: BTreeMap<String, String>) -> R<()> {
    let objects = out.join("objects");
    fs::create_dir(&objects).map_err(|e| e.to_string())?;
    let mut rows = BTreeMap::new();
    for (alias, source) in units {
        let program = syntax::parse(&source).map_err(|e| format!("{alias}: {}", e.message))?;
        let mut types = Vec::new();
        for decl in program.decls {
            let syntax::Decl::Data(name, _, ctors, _) = decl else {
                return Err(format!("{alias}: expected data declarations only"));
            };
            types.push((name, ctors));
        }
        let checker = data::load(&source).map_err(|e| format!("{alias}: {e}"))?;
        for (name, ctors) in types {
            let bytes = data::encode(&checker, &name).map_err(|e| format!("{alias}.{name}: {e}"))?;
            let mut row = store::put(&objects, &bytes).map_err(|e| e.to_string())?;
            for c in ctors {
                row.push('\t');
                row.push_str(&c.name);
            }
            if rows.insert((alias.clone(), name), row).is_some() {
                return Err("duplicate type name".into());
            }
        }
    }
    let mut index = String::new();
    for ((alias, name), row) in rows {
        index.push_str(&format!("{alias}\t{name}\t{row}\n"));
    }
    fs::write(out.join("names.tmp"), index).map_err(|e| e.to_string())?;
    fs::rename(out.join("names.tmp"), out.join("names.tsv")).map_err(|e| e.to_string())
}

/// Rebuild the store for MANIFEST and LOCK into the new folder `dest`.
pub fn rebuild(mpath: &str, mtext: &str, lpath: &str, locked: &str, dest: &Path) -> R<()> {
    let units = manifest::units(mpath, mtext, lpath, locked)?;
    fs::create_dir(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    if let Err(e) = build(dest, units) {
        let _ = fs::remove_dir_all(dest);
        return Err(e);
    }
    Ok(())
}

/// The hash imports and constructor names a program of this package sees: dependency `old`'s type
/// `Account` is imported as `old_Account`, so the program writes the type `Old_Account` and the
/// constructor `Old_Account.Account`; two versions of one library are two aliases, side by side.
pub fn imports(dest: &Path) -> R<(String, String)> {
    let index = fs::read_to_string(dest.join("names.tsv")).map_err(|e| e.to_string())?;
    let (mut imports, mut names) = (String::new(), String::new());
    for row in index.lines() {
        let cols: Vec<&str> = row.split('\t').collect();
        let [alias, ty, id, ctors @ ..] = cols.as_slice() else { return Err(format!("malformed names row: {row}")) };
        let a = format!("{}_{ty}", alias.replace('-', "_"));
        imports.push_str(&format!("import {a} = #{id}\n"));
        names.push_str(&format!("names {a} #{id} {}\n", ctors.join(" ")));
    }
    Ok((imports, names))
}
