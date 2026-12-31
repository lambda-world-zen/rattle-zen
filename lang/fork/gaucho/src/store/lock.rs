// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Hash imports resolved to a lock over the verified object store (ported from tools/gaucho-imports).
//! Imports are lines `import ALIAS = #PREFIX` (blank lines and `--` comments allowed); two aliases may
//! name two versions of one definition side by side. The lock is `gaucho-lock 1` then `ALIAS ID` per
//! import, sorted by alias, so the same imports in any order give the same bytes. Every id is the SHA-256
//! of an object whose bytes were read and checked. Refused, with no lock: a malformed line, a repeated
//! alias, a prefix that names no object or more than one, a corrupt object; on verify, a stale id, an
//! alias missing from the lock or left over in it, or a locked object missing or corrupt.

use crate::identity::sha256;
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

type R<T> = Result<T, String>;

fn hex(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn alias_name(s: &str) -> bool {
    s.split('.').all(|p| {
        p.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '\'')
    })
}

/// Every object name in `store` starting with `prefix`, damaged entries included, so they block a guess.
fn candidates(store: &Path, prefix: &str) -> R<Vec<String>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(store).map_err(|e| e.to_string())? {
        if let Ok(n) = entry.map_err(|e| e.to_string())?.file_name().into_string() {
            if n.len() == 64 && hex(&n) && n.starts_with(prefix) {
                found.push(n);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// The object's bytes, read and checked against its id.
pub fn verified(store: &Path, id: &str) -> R<Vec<u8>> {
    let path = store.join(id);
    match path.symlink_metadata() {
        Ok(m) if m.is_file() => {}
        Ok(_) => return Err(format!("object {id} is not a plain file")),
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(format!("missing object {id}")),
        Err(e) => return Err(e.to_string()),
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    if sha256::hex(&sha256::digest(&bytes)) != id {
        return Err(format!("corrupt object {id}"));
    }
    Ok(bytes)
}

/// alias -> prefix in alias order; `name` labels refusals as name:line.
pub fn imports(name: &str, text: &str) -> R<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split("--").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let parsed = line
            .strip_prefix("import ")
            .and_then(|rest| rest.split_once('='))
            .map(|(a, p)| (a.trim(), p.trim()))
            .and_then(|(a, p)| Some((a, p.strip_prefix('#')?)));
        let Some((alias, prefix)) = parsed else {
            return Err(format!("{name}:{}: expected import ALIAS = #PREFIX", n + 1));
        };
        if !alias_name(alias) {
            return Err(format!("{name}:{}: invalid alias {alias}", n + 1));
        }
        if prefix.is_empty() || prefix.len() > 64 || !hex(prefix) {
            return Err(format!("{name}:{}: invalid hash prefix #{prefix}", n + 1));
        }
        if out.insert(alias.to_string(), prefix.to_string()).is_some() {
            return Err(format!("{name}:{}: alias {alias} imported twice", n + 1));
        }
    }
    Ok(out)
}

/// The lock text for `imports`.
pub fn lock(store: &Path, imports: &BTreeMap<String, String>) -> R<String> {
    let mut text = String::from("gaucho-lock 1\n");
    for (alias, prefix) in imports {
        let found = candidates(store, prefix)?;
        let id = match found.as_slice() {
            [one] => one.clone(),
            [] => return Err(format!("{alias}: no object for #{prefix}")),
            many => return Err(format!("{alias}: #{prefix} is ambiguous, {} objects match", many.len())),
        };
        verified(store, &id)?;
        text += &format!("{alias} {id}\n");
    }
    Ok(text)
}

/// alias -> full id of a lock that still matches `imports` and `store`.
pub fn verify(store: &Path, imports: &BTreeMap<String, String>, lock_name: &str, text: &str) -> R<BTreeMap<String, String>> {
    let mut lines = text.lines();
    if lines.next() != Some("gaucho-lock 1") {
        return Err(format!("{lock_name}: not a gaucho lock"));
    }
    let mut locked = BTreeMap::new();
    for line in lines {
        let Some((alias, id)) = line.split_once(' ') else {
            return Err(format!("{lock_name}: malformed line {line}"));
        };
        if id.len() != 64 || !hex(id) || locked.insert(alias.to_string(), id.to_string()).is_some() {
            return Err(format!("{lock_name}: malformed or repeated entry {alias}"));
        }
    }
    for (alias, prefix) in imports {
        let Some(id) = locked.get(alias) else {
            return Err(format!("{alias}: not in the lock"));
        };
        if !id.starts_with(prefix.as_str()) {
            return Err(format!("{alias}: stale lock, {id} does not match #{prefix}"));
        }
        verified(store, id)?;
    }
    if let Some(extra) = locked.keys().find(|a| !imports.contains_key(*a)) {
        return Err(format!("{extra}: in the lock but no longer imported"));
    }
    Ok(locked)
}
