// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Data objects of the local store: canonical gaucho-data-v1 bytes (`identity::encode::data_bytes`),
//! constructor references (owner hash and position), and stored objects decoded back into fresh
//! declarations named by their verified id, so two versions load side by side. `merge` joins several
//! objects into one declaration set in which each reachable type is shared by its own hash.
//! Ported from tools/gaucho-data-id, same bytes, outputs and refusal words.

use crate::check::{self, CDecl, Checker};
use crate::identity::{encode::data_bytes, sha256, store};
use crate::syntax::{self, Decl};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;

const HEADER: &[u8] = b"gaucho-data-v1\0";

fn id_of(bytes: &[u8]) -> String {
    sha256::hex(&sha256::digest(bytes))
}

/// A checker over a source of data declarations only.
pub fn load(source: &str) -> Result<Checker, String> {
    let p = syntax::parse(source).map_err(|r| r.message)?;
    if !p.decls.iter().all(|d| matches!(d, Decl::Data(..))) {
        return Err("expected only data declarations".into());
    }
    let mut c = Checker::new(check::desugar(p).map_err(|r| r.message)?, vec![]);
    c.load().map_err(|r| r.message)?;
    Ok(c)
}

/// The canonical bytes of the data type `root`.
pub fn encode(c: &Checker, root: &str) -> Result<Vec<u8>, String> {
    data_bytes(&c.unit, root)
}

/// gaucho-ctor-v1: the declaring type's data hash and the constructor's zero-based position.
pub fn constructor(c: &Checker, name: &str) -> Result<Vec<u8>, String> {
    let mut found = None;
    for d in &c.unit.decls {
        if let CDecl::Data(owner, _, ctors, _) = d {
            for (ordinal, k) in ctors.iter().enumerate() {
                if k.name == name && found.replace((owner, ordinal)).is_some() {
                    return Err(format!("ambiguous constructor {name}"));
                }
            }
        }
    }
    let (owner, ordinal) = found.ok_or_else(|| format!("unknown constructor {name}"))?;
    let mut bytes = b"gaucho-ctor-v1\0".to_vec();
    bytes.extend(id_of(&encode(c, owner)?).as_bytes());
    bytes.extend((ordinal as u64).to_be_bytes());
    Ok(bytes)
}

fn verified(dir: &Path, prefix: &str) -> Result<(String, Vec<u8>), String> {
    store::get(dir, prefix).map_err(|r| r.to_string())
}

struct Reader<'a> {
    rest: &'a [u8],
    label: &'a dyn Fn(usize) -> Result<String, String>,
    discovered: usize,
    source: String,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (head, tail) = self.rest.split_at_checked(n).ok_or("truncated data object")?;
        self.rest = tail;
        Ok(head)
    }

    fn number(&mut self) -> Result<usize, String> {
        let n = u64::from_be_bytes(self.take(8)?.try_into().unwrap());
        usize::try_from(n).map_err(|_| "number too large".into())
    }

    fn symbol(&mut self) -> Result<&'a str, String> {
        let len = self.number()?;
        let s = self.take(len)?;
        if !s.first().is_some_and(u8::is_ascii_uppercase) || !s.iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'\'')) {
            return Err("invalid type or ability name".into());
        }
        Ok(std::str::from_utf8(s).unwrap())
    }

    fn field(&mut self, params: usize, depth: usize) -> Result<(), String> {
        if depth >= 64 {
            return Err("type nested too deeply".into());
        }
        match self.take(1)?[0] {
            b'v' => {
                let i = self.number()?;
                if i >= params {
                    return Err("invalid parameter slot".into());
                }
                write!(self.source, "p{i}").unwrap();
            }
            b'd' => {
                let i = self.number()?;
                if i > self.discovered {
                    return Err("skipped declaration slot".into());
                }
                if i == self.discovered {
                    self.discovered += 1;
                }
                write!(self.source, "D{}", (self.label)(i)?).unwrap();
            }
            b'p' => {
                let name = self.symbol()?;
                self.source.push_str(name);
            }
            tag @ (b'a' | b'f') => {
                let mut abilities = vec![];
                if tag == b'f' {
                    for _ in 0..self.number()? {
                        abilities.push(self.symbol()?);
                    }
                }
                self.source.push('(');
                self.field(params, depth + 1)?;
                if tag == b'f' {
                    self.source.push_str(" ->");
                    if !abilities.is_empty() {
                        write!(self.source, "{{{}}}", abilities.join(", ")).unwrap();
                    }
                }
                self.source.push(' ');
                self.field(params, depth + 1)?;
                self.source.push(')');
            }
            _ => return Err("unknown field tag".into()),
        }
        Ok(())
    }
}

/// Declarations for the object's graph, slot zero first; `label` names each slot's type.
fn render(bytes: &[u8], label: &dyn Fn(usize) -> Result<String, String>) -> Result<String, String> {
    let mut r = Reader { rest: bytes.strip_prefix(HEADER).ok_or("wrong data object version")?, label, discovered: 1, source: String::new() };
    if r.number()? != 0 {
        return Err("invalid root slot".into());
    }
    let mut slot = 0;
    while slot < r.discovered {
        let params = r.number()?;
        let count = r.number()?;
        // Parameters have no bytes of their own: bound them before the checker builds curried types.
        if params > 128 || count == 0 || count > 4096 {
            return Err("invalid data arity".into());
        }
        let owner = label(slot)?;
        write!(r.source, "data D{owner}").unwrap();
        for i in 0..params {
            write!(r.source, " p{i}").unwrap();
        }
        for ordinal in 0..count {
            let sep = if ordinal == 0 { '=' } else { '|' };
            write!(r.source, " {sep} C{owner}_{ordinal}").unwrap();
            let fields = r.number()?;
            if fields > 128 {
                return Err("too many constructor fields".into());
            }
            for _ in 0..fields {
                r.source.push(' ');
                r.field(params, 0)?;
            }
        }
        r.source.push('\n');
        slot += 1;
    }
    if !r.rest.is_empty() {
        return Err("trailing bytes in data object".into());
    }
    Ok(r.source)
}

/// A verified object's declarations, types D<id>_<slot>, constructors C<id>_<slot>_<n>. The object must
/// encode back to exactly its bytes, which rules out alternate spellings such as unsorted abilities.
pub fn declarations(id: &str, bytes: &[u8]) -> Result<String, String> {
    let source = render(bytes, &|slot| Ok(format!("{id}_{slot}")))?;
    if encode(&load(&source)?, &format!("D{id}_0"))? != bytes {
        return Err("noncanonical data object".into());
    }
    Ok(source)
}

/// Decode the stored object `prefix`.
pub fn decode(dir: &Path, prefix: &str) -> Result<String, String> {
    let (id, bytes) = verified(dir, prefix)?;
    declarations(&id, &bytes)
}

/// One declaration set for several objects: every reachable type re-rooted and named by its own hash,
/// so a type reached through two objects is declared once. Refused if sharing would change any hash.
pub fn merge(dir: &Path, prefixes: &[String]) -> Result<String, String> {
    let mut decls = BTreeMap::new();
    for prefix in prefixes {
        let (id, bytes) = verified(dir, prefix)?;
        let source = declarations(&id, &bytes)?;
        let c = load(&source)?;
        let mut roots = Vec::new();
        for slot in 0..source.lines().count() {
            let canonical = encode(&c, &format!("D{id}_{slot}"))?;
            roots.push((id_of(&canonical), canonical));
        }
        let shared = render(&bytes, &|slot| Ok(format!("{}_0", roots.get(slot).ok_or("missing declaration slot")?.0)))?;
        for ((hash, canonical), line) in roots.into_iter().zip(shared.lines()) {
            decls.entry(hash).or_insert((canonical, format!("{line}\n")));
        }
    }
    let source: String = decls.values().map(|(_, l)| l.as_str()).collect();
    let c = load(&source)?;
    // Two distinct slots of one object that are structurally equal would be coalesced, changing its
    // bytes; never give the altered graph the original id.
    for (hash, (canonical, _)) in decls {
        if encode(&c, &format!("D{hash}_0"))? != canonical {
            return Err(format!("merging equal slots changes data identity {hash}"));
        }
    }
    Ok(source)
}
