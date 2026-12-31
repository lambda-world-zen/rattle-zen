//! One ledger per receiver boot, shared by all connections. Serialize events
//! and enqueue their actions under the same lock. Never block there on I/O.
//! Times are receiver monotonic milliseconds. Arm a timer for next_due()
//! after each transition, including reservations. Drive due calls with Poll.
use protocol::{digest, Call, CallId, Hash, Limits, Message, Outcome, Reply};
use std::collections::BTreeMap;

/// Peer identity from the authenticated channel, never from the call.
pub type Key = (Hash, CallId);

#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub enum Action {
    Fetch,
    Execute,
    Stop,
    /// Kill the worker and revoke all handles before sending this reply.
    Kill(Reply),
    Reply(Reply),
    Attached,
    Idle,
    Changed,
    Invalid,
}

pub enum Event {
    Poll,
    Ready,
    Cancel,
    Disconnected,
    Reconnected,
    /// Trusted supervisor has checked the output signature and joined all
    /// children and finalisers. Only success or failure may arrive here.
    Finished(Outcome),
    Cleaned,
    Lost,
}

enum Phase {
    Reserved,
    Fetching,
    Running,
    Stopping,
    Done(Outcome),
}

struct Entry {
    request: Option<Hash>,
    phase: Phase,
    until: u64,
    lease: Option<u64>,
}

impl Entry {
    fn due(&self) -> u64 {
        self.until.min(self.lease.unwrap_or(u64::MAX))
    }

    fn settle(&mut self, id: CallId, outcome: Outcome, expiry: u64) -> Reply {
        self.phase = Phase::Done(outcome.clone());
        self.until = expiry;
        self.lease = None;
        Reply { id, outcome }
    }
}

pub struct Ledger {
    epoch: u64,
    sequence: u64,
    capacity: usize,
    retry_ms: u64,
    cleanup_ms: u64,
    lease_ms: u64,
    limits: Limits,
    entries: BTreeMap<Key, Entry>,
}

fn unknown(id: CallId) -> Action {
    Action::Reply(Reply {
        id,
        outcome: Outcome::Unknown,
    })
}

impl Ledger {
    /// Supply a fresh epoch on every restart. Never reuse one after losing
    /// the in-memory receipts. A reservation lasts one retry window.
    pub fn new(
        epoch: u64,
        capacity: usize,
        retry_ms: u64,
        cleanup_ms: u64,
        lease_ms: u64,
        limits: Limits,
    ) -> Self {
        assert!(retry_ms > 0 && cleanup_ms > 0);
        Self {
            epoch,
            sequence: 0,
            capacity,
            retry_ms,
            cleanup_ms,
            lease_ms,
            limits,
            entries: BTreeMap::new(),
        }
    }

    pub fn reserve(&mut self, peer: Hash, now: u64) -> Option<CallId> {
        self.entries
            .retain(|_, e| !matches!(e.phase, Phase::Reserved | Phase::Done(_)) || now < e.until);
        if self.entries.len() >= self.capacity {
            return None;
        }
        self.sequence = self.sequence.checked_add(1)?;
        let id = ((self.epoch as u128) << 64 | self.sequence as u128).to_be_bytes();
        self.entries.insert(
            (peer, id),
            Entry {
                request: None,
                phase: Phase::Reserved,
                until: now.saturating_add(self.retry_ms),
                lease: None,
            },
        );
        Some(id)
    }

    /// Supply the decoded, admitted call. A retry must repeat the original
    /// frame exactly. It cannot refresh a deadline or a disconnected lease.
    pub fn receive(&mut self, peer: Hash, call: &Call, now: u64) -> Action {
        let id = call.id;
        let Some(e) = self.entries.get_mut(&(peer, id)) else {
            return unknown(id);
        };
        if matches!(e.phase, Phase::Reserved | Phase::Done(_)) && now >= e.until {
            return unknown(id);
        }
        let Ok(bytes) = Message::Call(call.clone()).encode(&self.limits) else {
            return Action::Invalid;
        };
        let hash = digest(&bytes);
        if let Some(original) = e.request {
            if hash != original {
                return Action::Changed;
            }
        }
        match &e.phase {
            Phase::Reserved => {
                if call.remaining_ms == 0 || call.remaining_ms > self.limits.max_ms {
                    return Action::Invalid;
                }
                e.request = Some(hash);
                e.phase = Phase::Fetching;
                e.until = now.saturating_add(call.remaining_ms);
                Action::Fetch
            }
            Phase::Done(outcome) => Action::Reply(Reply {
                id,
                outcome: outcome.clone(),
            }),
            _ => Action::Attached,
        }
    }

    pub fn next_due(&self) -> Option<(u64, Key)> {
        self.entries.iter().map(|(k, e)| (e.due(), *k)).min()
    }

    /// Poll once per due key. Repeated stop events never extend cleanup.
    pub fn event(&mut self, key: Key, event: Event, now: u64) -> Action {
        let id = key.1;
        let Some(e) = self.entries.get_mut(&key) else {
            return Action::Idle;
        };
        let expiry = now.saturating_add(self.retry_ms);
        if matches!(e.phase, Phase::Reserved | Phase::Done(_)) && now >= e.until {
            self.entries.remove(&key);
            return Action::Idle;
        }
        match e.phase {
            Phase::Done(_) => return Action::Idle,
            Phase::Reserved => {
                // No fetch or worker exists yet, so cleanup is vacuous.
                return if matches!(event, Event::Cancel) {
                    Action::Reply(e.settle(id, Outcome::Cancelled, expiry))
                } else {
                    Action::Idle
                };
            }
            Phase::Stopping => {
                return if now >= e.until {
                    Action::Kill(e.settle(id, Outcome::Unknown, expiry))
                } else if matches!(event, Event::Cleaned) {
                    Action::Reply(e.settle(id, Outcome::Cancelled, expiry))
                } else if matches!(event, Event::Lost) {
                    Action::Reply(e.settle(id, Outcome::Unknown, expiry))
                } else {
                    Action::Idle
                };
            }
            _ => {}
        }
        if matches!(event, Event::Lost) {
            return Action::Reply(e.settle(id, Outcome::Unknown, expiry));
        }
        if matches!(event, Event::Disconnected) && e.lease.is_none() {
            e.lease = Some(now.saturating_add(self.lease_ms));
        }
        // Check time before a delayed Ready, reconnect or result can win.
        let due = e.due();
        if now >= due || matches!(event, Event::Cancel) {
            e.phase = Phase::Stopping;
            e.lease = None;
            e.until = now.min(due).saturating_add(self.cleanup_ms);
            if now >= e.until {
                return Action::Kill(e.settle(id, Outcome::Unknown, expiry));
            }
            return Action::Stop;
        }
        match event {
            Event::Reconnected => {
                e.lease = None;
                Action::Idle
            }
            Event::Ready if matches!(e.phase, Phase::Fetching) => {
                e.phase = Phase::Running;
                Action::Execute
            }
            Event::Finished(outcome) => {
                if !(matches!(outcome, Outcome::Failed(..))
                    || matches!(e.phase, Phase::Running) && matches!(outcome, Outcome::Ok(..)))
                {
                    return Action::Invalid;
                }
                let reply = Reply { id, outcome };
                if Message::Reply(reply.clone()).encode(&self.limits).is_err() {
                    return Action::Invalid;
                }
                Action::Reply(e.settle(id, reply.outcome, expiry))
            }
            _ => Action::Idle,
        }
    }
}
