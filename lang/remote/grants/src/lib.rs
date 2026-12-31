//! What a remote call may read. One table per receiver, shared by all workers.
//!
//! The rules are those proved on a model in deploy/rattle/grant-proof: a
//! handle covers only an object that both the caller and this receiver allow,
//! for the smaller size and the earlier deadline, for one call, until revoked,
//! and all its reads together never pass its size. This code is not that
//! model: check/check.rs compares the two.
//!
//! Life of a call, beside the ledger's actions:
//!   Fetch    admit()   refuse before any work if a grant can't be met
//!   Execute  issue()   the policy's time starts here, not during a compile
//!            read()    from the supervisor, for the worker on that channel
//!   Stop, Kill or any reply  close()
//! Close under the ledger's lock. An issue() that loses that race is refused,
//! because only admit() opens a call and the ledger says Fetch once per ID.
//!
//! The peer comes from the authenticated connection and the call from the
//! channel its worker was given. Neither is ever taken from what a worker says.
use protocol::{digest, Call, CallId, Hash};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

pub type Key = (Hash, CallId);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Too many open calls.
    Busy,
    /// This call was already admitted or already has its handles.
    Again,
    /// Never admitted, or closed.
    Closed,
    /// The policy has no rule for this peer and object.
    NotAllowed,
    /// The same object twice in one call, or a grant of no bytes.
    BadGrant,
    Expired,
    /// Unknown, revoked or another call's. A worker isn't told which.
    NoHandle,
    /// More bytes than one read may carry.
    TooLong,
    /// More bytes than the handle has left.
    OverLimit,
    /// Outside the object.
    OutOfRange,
}

/// What a worker is given for one grant, in the order of the call's grants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle {
    pub id: u64,
    pub object: Hash,
    pub size: u64,
    /// All reads together.
    pub max_bytes: u64,
    /// Receiver's clock. The first moment it no longer holds.
    pub until: u64,
}

struct Rule {
    bytes: Arc<[u8]>,
    max_bytes: u64,
    ms: u64,
}

/// A caller's grant, its time already turned into the receiver's clock.
struct Asked {
    object: Hash,
    max_bytes: u64,
    until: u64,
}

struct Live {
    key: Key,
    object: Hash,
    bytes: Arc<[u8]>,
    left: u64,
    until: u64,
}

struct State {
    /// The latest time seen, so a clock that steps back revives nothing.
    now: u64,
    next: u64,
    rules: BTreeMap<Pair, Rule>,
    /// None once the handles are issued.
    calls: BTreeMap<Key, Option<Vec<Asked>>>,
    live: BTreeMap<u64, Live>,
}

/// Peer and object.
type Pair = (Hash, Hash);

pub struct Grants<C> {
    clock: C,
    calls: usize,
    chunk: usize,
    state: Mutex<State>,
}

impl<C: Fn() -> u64> Grants<C> {
    /// `clock` is the receiver's monotonic milliseconds, the ledger's clock.
    /// `calls` bounds the open calls and `chunk` one read, so the lock is held
    /// only for a short copy.
    pub fn new(clock: C, calls: usize, chunk: usize) -> Self {
        let state = State { now: 0, next: 1, rules: BTreeMap::new(), calls: BTreeMap::new(), live: BTreeMap::new() };
        Grants { clock, calls, chunk, state: Mutex::new(state) }
    }

    /// The time is read under the lock: a read that waited is judged when it
    /// runs, not when it was asked for. A poisoned lock stops everything.
    fn lock(&self) -> MutexGuard<'_, State> {
        let mut s = self.state.lock().expect("grant table poisoned");
        s.now = s.now.max((self.clock)());
        s
    }

    /// Let `peer` read these bytes: at most `max_bytes` in one call, for `ms`
    /// from when its worker starts. Returns the object's hash, computed here.
    /// Replaces an earlier rule and revokes what was issued under it.
    pub fn allow(&self, peer: Hash, bytes: Arc<[u8]>, max_bytes: u64, ms: u64) -> Hash {
        let object = digest(&bytes);
        let mut s = self.lock();
        s.revoke(peer, object);
        s.rules.insert((peer, object), Rule { bytes, max_bytes, ms });
        object
    }

    /// Take the permission back. When this returns no read is under way and
    /// none will be answered. Bytes already handed out are out.
    pub fn revoke(&self, peer: Hash, object: Hash) {
        self.lock().revoke(peer, object);
    }

    /// Record what the caller grants. All of it must be allowed, or the call
    /// is refused whole. The caller's time runs from here.
    pub fn admit(&self, peer: Hash, call: &Call) -> Result<(), Refused> {
        let mut s = self.lock();
        let key = (peer, call.id);
        if s.calls.contains_key(&key) {
            return Err(Refused::Again);
        }
        if s.calls.len() >= self.calls {
            return Err(Refused::Busy);
        }
        let mut asked: Vec<Asked> = Vec::with_capacity(call.grants.len());
        for g in &call.grants {
            // Two grants on one object would add up to more than either.
            if g.max_bytes == 0 || asked.iter().any(|a| a.object == g.object) {
                return Err(Refused::BadGrant);
            }
            if !s.rules.contains_key(&(peer, g.object)) {
                return Err(Refused::NotAllowed);
            }
            let until = s.now.saturating_add(g.ms.min(call.remaining_ms));
            asked.push(Asked { object: g.object, max_bytes: g.max_bytes as u64, until });
        }
        s.calls.insert(key, Some(asked));
        Ok(())
    }

    /// Hand out the handles, once, against the policy as it is now. Any grant
    /// that no longer holds refuses the call and closes it.
    pub fn issue(&self, key: Key) -> Result<Vec<Handle>, Refused> {
        let mut s = self.lock();
        let asked = s.calls.get_mut(&key).ok_or(Refused::Closed)?.take().ok_or(Refused::Again)?;
        let mut handles = Vec::with_capacity(asked.len());
        for a in asked {
            match s.grant(key, a) {
                Ok(h) => handles.push(h),
                Err(e) => {
                    s.close(key);
                    return Err(e);
                }
            }
        }
        Ok(handles)
    }

    /// Exactly `len` bytes at `offset`, or a refusal that costs nothing.
    pub fn read(&self, key: Key, handle: u64, offset: u64, len: usize) -> Result<Vec<u8>, Refused> {
        let mut s = self.lock();
        let now = s.now;
        let h = s.live.get_mut(&handle).filter(|h| h.key == key).ok_or(Refused::NoHandle)?;
        if now >= h.until {
            return Err(Refused::Expired);
        }
        if len > self.chunk {
            return Err(Refused::TooLong);
        }
        if len as u64 > h.left {
            return Err(Refused::OverLimit);
        }
        let start = usize::try_from(offset).map_err(|_| Refused::OutOfRange)?;
        let end = start.checked_add(len).ok_or(Refused::OutOfRange)?;
        let bytes = h.bytes.get(start..end).ok_or(Refused::OutOfRange)?.to_vec();
        h.left -= len as u64;
        Ok(bytes)
    }

    /// The call is over: its handles are revoked, as by revoke().
    pub fn close(&self, key: Key) {
        self.lock().close(key);
    }

    /// Open calls and live handles, for the supervisor's own records.
    pub fn open(&self) -> (usize, usize) {
        let s = self.lock();
        (s.calls.len(), s.live.len())
    }
}

impl State {
    fn grant(&mut self, key: Key, a: Asked) -> Result<Handle, Refused> {
        let rule = self.rules.get(&(key.0, a.object)).ok_or(Refused::NotAllowed)?;
        let max_bytes = a.max_bytes.min(rule.max_bytes);
        let until = a.until.min(self.now.saturating_add(rule.ms));
        if self.now >= until {
            return Err(Refused::Expired);
        }
        let id = self.next;
        self.next += 1;
        let bytes = rule.bytes.clone();
        let size = bytes.len() as u64;
        self.live.insert(id, Live { key, object: a.object, bytes, left: max_bytes, until });
        Ok(Handle { id, object: a.object, size, max_bytes, until })
    }

    fn revoke(&mut self, peer: Hash, object: Hash) {
        self.rules.remove(&(peer, object));
        self.live.retain(|_, h| (h.key.0, h.object) != (peer, object));
    }

    fn close(&mut self, key: Key) {
        self.calls.remove(&key);
        self.live.retain(|_, h| h.key != key);
    }
}
