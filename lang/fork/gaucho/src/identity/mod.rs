// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Definition identity. A checked, linked definition is encoded canonically (`encode`) and named by the
//! SHA-256 of those bytes; objects are kept in a verified store (`store`). Renaming binders, functions,
//! classes, type parameters or data types, or reordering declarations, keeps an identity; a changed body,
//! type, ability, chosen instance, constructor position or any dependency changes it.

pub mod encode;
pub mod sha256;
pub mod store;

use crate::check::{Checker, Target};
use crate::linked;

/// Version tags an identity object may start with.
pub const DEFINITION: &[u8] = b"gaucho-generic-v3\0";
pub const DATA: &[u8] = b"gaucho-data-v1\0";

pub struct Identity {
    pub name: String,
    pub id: String,
    pub bytes: Vec<u8>,
}

/// The identity of every definition reachable from main, in link order.
pub fn identify(c: &mut Checker) -> Result<Vec<Identity>, String> {
    let graph = linked::link(c)?;
    let mut out = Vec::new();
    for (i, f) in graph.iter().enumerate() {
        if let Target::Def(name) = &f.target {
            let bytes = encode::encode(c, &graph, i)?;
            out.push(Identity { name: name.clone(), id: sha256::hex(&sha256::digest(&bytes)), bytes });
        }
    }
    Ok(out)
}

/// The identity of one definition reachable from main.
pub fn identify_one(c: &mut Checker, name: &str) -> Result<Identity, String> {
    identify(c)?
        .into_iter()
        .find(|x| x.name == name)
        .ok_or_else(|| format!("{name} is not reachable from main"))
}

/// The canonical data bytes and identity of a data type.
pub fn identify_data(c: &Checker, name: &str) -> Result<Identity, String> {
    let bytes = encode::data_bytes(&c.unit, name)?;
    Ok(Identity { name: name.into(), id: sha256::hex(&sha256::digest(&bytes)), bytes })
}

/// A stored object by prefix: verified against its name and carrying a known version tag.
pub fn fetch(dir: &std::path::Path, prefix: &str) -> Result<(String, Vec<u8>), String> {
    let (id, bytes) = store::get(dir, prefix).map_err(|r| r.to_string())?;
    if !bytes.starts_with(DEFINITION) && !bytes.starts_with(DATA) {
        return Err(format!("unknown object kind #{id}"));
    }
    Ok((id, bytes))
}
