// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! What this receiver lets each paired peer read, kept as one file per peer and object under
//! HOME/allow and enforced by the grant table (lang/remote/grants). The file is looked at on every
//! read, so taking a permission back in another terminal stops a program that is running.
//! Nothing is allowed until the receiver's owner says so: a grant in a call only narrows this.

use grants::{Grants, Key, Refused};
use protocol::{hex, Call, Hash};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Which file a rule was read from: replacing it makes another.
type Seen = (u64, i64, i64, u64);

pub struct Policy {
    dir: PathBuf,
    grants: Grants<Box<dyn Fn() -> u64 + Send + Sync>>,
    loaded: Mutex<BTreeMap<(Hash, Hash), Seen>>,
}

fn file(dir: &Path, peer: &Hash, object: &Hash) -> PathBuf {
    dir.join(hex(peer)).join(hex(object))
}

/// Let `peer` read these bytes: at most `max_bytes` in one call, for `ms` from when its program starts.
pub fn allow(dir: &Path, peer: &Hash, bytes: &[u8], max_bytes: u64, ms: u64) -> Result<Hash, String> {
    let object = protocol::digest(bytes);
    let to = file(dir, peer, &object);
    let folder = to.parent().unwrap();
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let part = folder.join(format!(".{}", hex(&super::auth::random::<8>()?)));
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&part).map_err(|e| e.to_string())?;
    f.write_all(&[format!("{max_bytes} {ms}\n").as_bytes(), bytes].concat()).map_err(|e| e.to_string())?;
    std::fs::rename(&part, &to).map_err(|e| e.to_string())?;
    Ok(object)
}

/// Take it back. A program reading it now is stopped at its next read.
pub fn revoke(dir: &Path, peer: &Hash, object: &Hash) -> Result<(), String> {
    std::fs::remove_file(file(dir, peer, object)).map_err(|e| format!("nothing to take back: {e}"))
}

pub fn words(r: Refused) -> &'static str {
    match r {
        Refused::NotAllowed => "this receiver does not allow that object",
        Refused::BadGrant => "an object granted twice, or for no bytes",
        Refused::Expired => "the grant has expired",
        Refused::NoHandle => "the grant was taken back",
        Refused::OverLimit => "more bytes than granted",
        Refused::OutOfRange | Refused::TooLong => "outside the object",
        Refused::Busy | Refused::Again | Refused::Closed => "the call has no grants open",
    }
}

impl Policy {
    pub fn new(dir: &Path) -> Policy {
        let start = Instant::now();
        let clock: Box<dyn Fn() -> u64 + Send + Sync> = Box::new(move || start.elapsed().as_millis() as u64);
        Policy { dir: dir.into(), grants: Grants::new(clock, 64, 4096), loaded: Mutex::new(BTreeMap::new()) }
    }

    /// Bring the table up to date with the file. Anything but a sound rule is no rule.
    fn refresh(&self, peer: Hash, object: Hash) {
        let path = file(&self.dir, &peer, &object);
        let mut loaded = self.loaded.lock().unwrap();
        let seen = match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() => Some((m.ino(), m.mtime(), m.mtime_nsec(), m.len())),
            Err(e) if e.kind() != ErrorKind::NotFound => {
                eprintln!("allow {}: {e}", hex(&object));
                None
            }
            _ => None,
        };
        if seen.is_some() && loaded.get(&(peer, object)) == seen.as_ref() {
            return;
        }
        self.grants.revoke(peer, object);
        loaded.remove(&(peer, object));
        let (Some(seen), Ok(all)) = (seen, std::fs::read(&path)) else { return };
        let Some(end) = all.iter().position(|b| *b == b'\n') else { return };
        let head = String::from_utf8_lossy(&all[..end]).into_owned();
        let mut n = head.split(' ').map(|w| w.parse::<u64>());
        let (Some(Ok(max_bytes)), Some(Ok(ms)), None) = (n.next(), n.next(), n.next()) else { return };
        let bytes: Arc<[u8]> = all[end + 1..].into();
        if protocol::digest(&bytes) != object {
            return eprintln!("allow {}: the file does not match its name", hex(&object));
        }
        self.grants.allow(peer, bytes, max_bytes, ms);
        loaded.insert((peer, object), seen);
    }

    /// Before any work for a call: every grant it brings must be allowed. Close what this opens.
    pub fn admit(&self, peer: Hash, call: &Call) -> Result<Open<'_>, String> {
        for g in &call.grants {
            self.refresh(peer, g.object);
        }
        self.grants.admit(peer, call).map_err(|r| words(r).to_string())?;
        Ok(Open { policy: self, key: (peer, call.id), handles: Vec::new() })
    }
}

/// One admitted call. Its handles never leave the receiver: the program says only which of its own
/// grants it reads. All of them end with this value, however the call ends.
pub struct Open<'a> {
    policy: &'a Policy,
    key: Key,
    handles: Vec<grants::Handle>,
}

impl Open<'_> {
    /// The receiver's own time starts now, when the program is ready to run.
    pub fn issue(&mut self) -> Result<(), String> {
        self.handles = self.policy.grants.issue(self.key).map_err(|r| words(r).to_string())?;
        Ok(())
    }

    /// The byte at `at` of the call's grant number `grant`, 256 past the end.
    pub fn read(&self, grant: usize, at: u64) -> Result<u16, String> {
        let h = self.handles.get(grant).ok_or("no such grant")?;
        self.policy.refresh(self.key.0, h.object);
        let table = &self.policy.grants;
        let got = if at >= h.size { table.read(self.key, h.id, h.size, 0) } else { table.read(self.key, h.id, at, 1) };
        got.map(|b| b.first().map_or(256, |b| *b as u16)).map_err(|r| words(r).to_string())
    }
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        self.policy.grants.close(self.key);
    }
}
