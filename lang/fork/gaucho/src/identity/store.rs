// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! A folder of canonical objects named by the SHA-256 of their bytes. Every read is verified against its
//! name; a prefix resolves only when exactly one object starts with it. Missing, malformed, ambiguous
//! and corrupt objects are refused and give no bytes.

use super::sha256::{digest, hex};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::Path;

#[derive(Debug, PartialEq)]
pub enum Refusal {
    InvalidPrefix,
    Ambiguous(String),
    Missing(String),
    InvalidFile(String),
    Corrupt(String),
    Different(String),
    Io(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Refusal::InvalidPrefix => write!(f, "invalid prefix: 1 to 64 lower-case hexadecimal digits"),
            Refusal::Ambiguous(p) => write!(f, "ambiguous prefix #{p}: more than one object starts with it"),
            Refusal::Missing(p) => write!(f, "missing object #{p}"),
            Refusal::InvalidFile(id) => write!(f, "invalid object file #{id}"),
            Refusal::Corrupt(id) => write!(f, "corrupt object #{id}: its bytes do not hash to its name"),
            Refusal::Different(id) => write!(f, "different bytes already stored under #{id}"),
            Refusal::Io(e) => write!(f, "{e}"),
        }
    }
}

fn io(e: std::io::Error) -> Refusal {
    Refusal::Io(e.to_string())
}

fn is_hex(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The one full id in `dir` that starts with `prefix`.
pub fn resolve(dir: &Path, prefix: &str) -> Result<String, Refusal> {
    if prefix.is_empty() || prefix.len() > 64 || !is_hex(prefix) {
        return Err(Refusal::InvalidPrefix);
    }
    let mut found = None;
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(Refusal::Missing(prefix.into())),
        Err(e) => return Err(io(e)),
    };
    for entry in entries {
        let Ok(name) = entry.map_err(io)?.file_name().into_string() else { continue };
        if name.len() == 64 && is_hex(&name) && name.starts_with(prefix) && found.replace(name).is_some() {
            return Err(Refusal::Ambiguous(prefix.into()));
        }
    }
    found.ok_or_else(|| Refusal::Missing(prefix.into()))
}

/// The verified bytes of the object `id`.
pub fn read(dir: &Path, id: &str) -> Result<Vec<u8>, Refusal> {
    let path = dir.join(id);
    match path.symlink_metadata() {
        Ok(m) if m.is_file() => {}
        Ok(_) => return Err(Refusal::InvalidFile(id.into())),
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(Refusal::Missing(id.into())),
        Err(e) => return Err(io(e)),
    }
    let bytes = fs::read(path).map_err(io)?;
    if hex(&digest(&bytes)) != id {
        return Err(Refusal::Corrupt(id.into()));
    }
    Ok(bytes)
}

/// Resolve a prefix and read the verified object.
pub fn get(dir: &Path, prefix: &str) -> Result<(String, Vec<u8>), Refusal> {
    let id = resolve(dir, prefix)?;
    let bytes = read(dir, &id)?;
    Ok((id, bytes))
}

/// Store `bytes` under their SHA-256 and give the full id. A complete file is published by a hard link,
/// so a reader never sees half an object and an earlier object under the same id is never replaced.
pub fn put(dir: &Path, bytes: &[u8]) -> Result<String, Refusal> {
    let id = hex(&digest(bytes));
    fs::create_dir_all(dir).map_err(io)?;
    let tmp = dir.join(format!(".{}-{id}", std::process::id()));
    let mut file = File::create_new(&tmp).map_err(io)?;
    let result = (|| {
        file.write_all(bytes).map_err(io)?;
        file.sync_all().map_err(io)?;
        match fs::hard_link(&tmp, dir.join(&id)) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => match read(dir, &id) {
                Ok(old) if old == bytes => Ok(()),
                Ok(_) => Err(Refusal::Different(id.clone())),
                Err(r) => Err(r),
            },
            other => other.map_err(io),
        }
    })();
    let cleanup = fs::remove_file(&tmp);
    result?;
    cleanup.map_err(io)?;
    Ok(id)
}
