// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! A declarative Gaucho package file and a reproducible lock of every dependency source blob (ported
//! from tools/gaucho-manifest). The package file holds only data:
//!
//! ```text
//! [package]
//! name = "app"
//! version = "1.0.0"
//!
//! [dependencies]
//! math = { git = "../math", commit = "<40 hex>", tree = "<40 hex>" }
//! ```
//!
//! Nothing in it runs: build scripts, hooks and any key or section not listed above are refused. A
//! dependency is a local Git repository pinned by full commit and tree ids; refs, versions and prefixes
//! are refused. Sources are read through `crate::store::git`, which hashes every object again, so a
//! tampered object is refused before use. The lock is `gaucho-source-lock 1`, the package, one
//! `dependency` row per alias and one `source ALIAS BLOB SIZE PATH` row per tracked .gh file, sorted,
//! so the same package file gives the same bytes from any folder and in any order.

use crate::store::git::{self, Pinned};
use std::collections::BTreeMap;
use std::path::Path;

type R<T> = Result<T, String>;

pub struct Dep {
    pub git: String,
    pub commit: String,
    pub tree: String,
}

pub struct Manifest {
    pub name: String,
    pub version: String,
    pub deps: BTreeMap<String, Dep>,
}

fn runs_code(key: &str) -> bool {
    ["build", "script", "hook", "install", "command", "exec", "run"].iter().any(|w| key.contains(w))
}

fn is_name(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some('a'..='z')) && c.all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-' | '_'))
}

fn is_version(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && !(p.len() > 1 && p.starts_with('0')))
}

fn is_id(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A quoted string with no escapes, and the rest of the line.
fn string<'a>(s: &'a str, at: &str) -> R<(String, &'a str)> {
    let s = s.trim_start();
    let body = s.strip_prefix('"').ok_or_else(|| format!("{at}: expected a quoted string"))?;
    let end = body.find('"').ok_or_else(|| format!("{at}: unterminated string"))?;
    let v = &body[..end];
    if v.contains('\\') || v.chars().any(|c| c.is_control()) {
        return Err(format!("{at}: escapes and control characters are not accepted in strings"));
    }
    Ok((v.to_string(), &body[end + 1..]))
}

fn line_end(rest: &str, at: &str) -> R<()> {
    let r = rest.trim();
    if r.is_empty() || r.starts_with('#') { Ok(()) } else { Err(format!("{at}: unexpected '{r}'")) }
}

fn refuse_key(key: &str, at: &str, known: &str) -> String {
    if runs_code(key) {
        format!("{at}: '{key}' would run code; build scripts and hooks are not accepted")
    } else {
        format!("{at}: unknown key '{key}' (known: {known})")
    }
}

fn dependency(key: &str, value: &str, at: &str) -> R<Dep> {
    let mut body = value.trim_start().strip_prefix('{').ok_or_else(|| {
        format!("{at}: dependency '{key}' must be {{ git = \"PATH\", commit = \"ID\", tree = \"ID\" }}")
    })?;
    let mut fields: BTreeMap<&str, String> = BTreeMap::new();
    loop {
        body = body.trim_start();
        if let Some(r) = body.strip_prefix('}') {
            line_end(r, at)?;
            break;
        }
        let (k, r) = body.split_once('=').ok_or_else(|| format!("{at}: unclosed dependency table"))?;
        let k: &str = match k.trim().trim_end_matches(',').trim() {
            "git" => "git",
            "commit" => "commit",
            "tree" => "tree",
            other => return Err(refuse_key(other, at, "git, commit, tree")),
        };
        let (v, r) = string(r, at)?;
        if fields.insert(k, v).is_some() {
            return Err(format!("{at}: '{k}' given twice"));
        }
        let r = r.trim_start();
        body = r.strip_prefix(',').unwrap_or(r);
    }
    let mut get = |f: &str| fields.remove(f).ok_or_else(|| format!("{at}: dependency '{key}' needs git, commit and tree; '{f}' is missing"));
    let (git, commit, tree) = (get("git")?, get("commit")?, get("tree")?);
    for (what, id) in [("commit", &commit), ("tree", &tree)] {
        if !is_id(id) {
            return Err(format!("{at}: invalid {what} '{id}' for '{key}': give the full 40-digit lowercase SHA-1, not a ref or prefix"));
        }
    }
    if git.is_empty() {
        return Err(format!("{at}: empty git path for '{key}'"));
    }
    Ok(Dep { git, commit, tree })
}

/// Read a package file; anything that is not plain data is refused with its line.
pub fn parse(text: &str) -> R<Manifest> {
    let (mut name, mut version) = (None, None);
    let mut deps = BTreeMap::new();
    let mut section = "";
    let mut seen = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let at = format!("line {}", i + 1);
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(h) = line.strip_prefix('[') {
            let (h, rest) = h.split_once(']').ok_or_else(|| format!("{at}: unclosed section"))?;
            line_end(rest, &at)?;
            section = match h.trim() {
                "package" => "package",
                "dependencies" => "dependencies",
                h if runs_code(h) => return Err(format!("{at}: section [{h}] would run code; build scripts and hooks are not accepted")),
                h => return Err(format!("{at}: unknown section [{h}] (known: package, dependencies)")),
            };
            if seen.contains(&section) {
                return Err(format!("{at}: section [{section}] given twice"));
            }
            seen.push(section);
            continue;
        }
        let (key, value) = line.split_once('=').ok_or_else(|| format!("{at}: expected key = value"))?;
        let key = key.trim();
        match section {
            "" => return Err(format!("{at}: '{key}' is outside any section")),
            "package" => {
                let slot = match key {
                    "name" => &mut name,
                    "version" => &mut version,
                    _ => return Err(refuse_key(key, &at, "name, version")),
                };
                if slot.is_some() {
                    return Err(format!("{at}: '{key}' given twice"));
                }
                let (v, rest) = string(value, &at)?;
                line_end(rest, &at)?;
                *slot = Some(v);
            }
            _ => {
                if !is_name(key) {
                    return Err(format!("{at}: invalid dependency alias '{key}'"));
                }
                if deps.contains_key(key) {
                    return Err(format!("{at}: dependency '{key}' given twice"));
                }
                deps.insert(key.to_string(), dependency(key, value, &at)?);
            }
        }
    }
    let name = name.ok_or("[package] needs a name")?;
    let version = version.ok_or("[package] needs a version")?;
    if !is_name(&name) {
        return Err(format!("invalid package name '{name}'"));
    }
    if !is_version(&version) {
        return Err(format!("invalid version '{version}': give MAJOR.MINOR.PATCH"));
    }
    Ok(Manifest { name, version, deps })
}

/// A dependency's repository, relative to the package file's folder.
pub fn repo_of(manifest: &Path, git: &str) -> String {
    let base = manifest.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    base.join(git).to_string_lossy().into_owned()
}

fn open(manifest: &Path, d: &Dep) -> R<Pinned> {
    Pinned::open(&repo_of(manifest, &d.git), &d.commit, &d.tree)
}

/// The lock for a package file at `path`, every source read from its pinned tree.
pub fn lock(path: &Path, m: &Manifest) -> R<String> {
    let mut lock = format!("gaucho-source-lock 1\npackage {} {}\n", m.name, m.version);
    for (alias, d) in &m.deps {
        lock += &format!("dependency {alias} {} {} {}\n", d.commit, d.tree, d.git);
    }
    for (alias, d) in &m.deps {
        let mut files = open(path, d)?.sources()?;
        files.sort_by(|a, b| a.1.cmp(&b.1));
        for (id, p, bytes) in files {
            lock += &format!("source {alias} {id} {} {p}\n", bytes.len());
        }
    }
    Ok(lock)
}

/// Recompute the lock offline and refuse any difference, naming the first line that differs.
pub fn verify(mpath: &str, mtext: &str, lpath: &str, locked: &str) -> R<Manifest> {
    let m = parse(mtext)?;
    let fresh = lock(Path::new(mpath), &m)?;
    if fresh != locked {
        let (a, b): (Vec<&str>, Vec<&str>) = (locked.lines().collect(), fresh.lines().collect());
        let place = match (0..a.len().max(b.len())).find(|&i| a.get(i) != b.get(i)) {
            // The same lines in other bytes: carriage returns, or no last newline.
            None => "in how its lines end".to_string(),
            Some(i) => {
                let show = |l: Option<&&str>| l.map(|s| format!("'{s}'")).unwrap_or("nothing".into());
                format!("at line {}: lock has {}, sources give {}", i + 1, show(a.get(i)), show(b.get(i)))
            }
        };
        return Err(format!("lock {lpath} does not match {mpath} {place}; run lock again after checking the change"));
    }
    Ok(m)
}

/// Git's blob id of `bytes`.
pub fn blob_id(bytes: &[u8]) -> String {
    let mut framed = format!("blob {}\0", bytes.len()).into_bytes();
    framed.extend_from_slice(bytes);
    git::sha1(&framed).iter().map(|b| format!("{b:02x}")).collect()
}

/// The locked source rows: (alias, blob id, path), in lock order.
fn sources(locked: &str) -> R<Vec<(&str, &str, &str)>> {
    let mut out = Vec::new();
    for row in locked.lines().filter(|r| r.starts_with("source ")) {
        let parts: Vec<&str> = row.splitn(5, ' ').collect();
        let [_, alias, id, _, path] = parts[..] else { return Err("invalid source row".into()) };
        out.push((alias, id, path));
    }
    Ok(out)
}

/// One locked source, after the lock is verified and its bytes hash to the locked blob.
pub fn cat(mpath: &str, mtext: &str, lpath: &str, locked: &str, alias: &str, path: &str) -> R<Vec<u8>> {
    let m = verify(mpath, mtext, lpath, locked)?;
    let d = m.deps.get(alias).ok_or_else(|| format!("no dependency '{alias}' in {mpath}"))?;
    let want = sources(locked)?
        .into_iter()
        .find(|(a, _, p)| *a == alias && *p == path)
        .map(|(_, id, _)| id)
        .ok_or_else(|| format!("'{path}' is not a locked source of '{alias}'"))?;
    let bytes = open(Path::new(mpath), d)?.source(path)?;
    if blob_id(&bytes) != want {
        return Err(format!("{alias}:{path} does not hash to its locked id {want}"));
    }
    Ok(bytes)
}

/// Verify once, then each dependency's locked sources joined into one unit, every blob checked again
/// against the lock before it becomes part of a unit.
pub fn units(mpath: &str, mtext: &str, lpath: &str, locked: &str) -> R<BTreeMap<String, String>> {
    let m = verify(mpath, mtext, lpath, locked)?;
    let mut open_deps: BTreeMap<&str, Pinned> = BTreeMap::new();
    let mut units = BTreeMap::<String, String>::new();
    for (alias, id, path) in sources(locked)? {
        let d = m.deps.get(alias).ok_or("source row for an unknown dependency")?;
        if !open_deps.contains_key(alias) {
            open_deps.insert(alias, open(Path::new(mpath), d)?);
        }
        let bytes = open_deps.get_mut(alias).unwrap().source(path)?;
        if blob_id(&bytes) != id {
            return Err("source differs from locked blob".into());
        }
        let unit = units.entry(alias.into()).or_default();
        unit.push_str(std::str::from_utf8(&bytes).map_err(|_| "invalid source UTF-8")?);
        unit.push('\n');
    }
    Ok(units)
}
