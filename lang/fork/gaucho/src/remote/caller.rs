// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! The caller's side: a link to one peer that runs any number of calls on one connection. Each call is
//! a fiber: join it, cancel it, or drop it, which cancels it and waits, so no call outlives the scope
//! that started it. If the connection breaks while calls are under way the link dials again and sends
//! the very same calls: the receiver attaches each to the fiber it already runs or reads out its saved
//! outcome, and starts nothing twice. A call the receiver can no longer account for is Unknown, never
//! tried again.

use super::auth::{Duplex, Session, QUIET};
use super::peer::{supply, Called};
use super::program::Program;
use protocol::{Call, CallId, Grant, Message, Outcome, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const PING: Duration = Duration::from_secs(1);
/// A line is given up when nothing comes for this long, and so is a dial that gets no answer. The receiver
/// keeps a call for its lease after losing the line, which must be longer than both together.
pub const QUIET_AFTER: Duration = Duration::from_secs(3);
const REDIAL: Duration = Duration::from_millis(200);
/// Beyond a call's own time: the receiver's clean-up, and time to dial again and ask.
const GRACE: Duration = Duration::from_secs(10);

struct Out {
    call: Call,
    program: Arc<Program>,
    sent: usize,
    cancel: bool,
    until: Instant,
    done: Option<Result<Called, String>>,
}

#[derive(Default)]
struct Calls {
    reserved: VecDeque<Option<CallId>>,
    open: HashMap<CallId, Out>,
    /// Why the link takes no more calls.
    over: Option<String>,
}

impl Calls {
    fn waiting(&self) -> bool {
        self.open.values().any(|o| o.done.is_none())
    }
}

struct Shared<S> {
    dial: Box<dyn Fn() -> Result<Session<S>, String> + Send + Sync>,
    tx: Mutex<Option<Session<S>>>,
    calls: Mutex<Calls>,
    changed: Condvar,
}

pub struct Link<S: Duplex>(Arc<Shared<S>>);

/// One call under way on the peer.
pub struct Fiber<S: Duplex> {
    link: Arc<Shared<S>>,
    id: CallId,
}

impl<S: Duplex> Link<S> {
    /// `dial` opens an authenticated session with the peer, now and whenever the connection is lost.
    pub fn open(dial: impl Fn() -> Result<Session<S>, String> + Send + Sync + 'static) -> Result<Link<S>, String> {
        let link = Arc::new(Shared { dial: Box::new(dial), tx: Mutex::new(None), calls: Mutex::new(Calls::default()), changed: Condvar::new() });
        let rx = link.connect()?;
        let (reader, pinger) = (link.clone(), link.clone());
        std::thread::spawn(move || reader.listen(rx));
        std::thread::spawn(move || pinger.ping());
        Ok(Link(link))
    }

    /// Start `program` on the peer. Its time runs from when the peer has the call.
    pub fn start(&self, program: Arc<Program>, grants: Vec<Grant>, input: Value, ms: u64) -> Result<Fiber<S>, String> {
        let link = &self.0;
        link.send(&Message::Reserve)?;
        let limit = Instant::now() + GRACE;
        let mut st = link.calls.lock().unwrap();
        let id = loop {
            if let Some(id) = st.reserved.pop_front() {
                break id.ok_or("the receiver is full")?;
            }
            if let Some(why) = &st.over {
                return Err(why.clone());
            }
            let left = limit.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("the receiver gave no call ID".into());
            }
            st = link.changed.wait_timeout(st, left).unwrap().0;
        };
        let s = &program.signature;
        let call = Call { id, root: program.root, signature: s.signature, remaining_ms: ms, grants, ty: s.input.clone(), input };
        let until = Instant::now() + Duration::from_millis(ms) + GRACE;
        st.open.insert(id, Out { call: call.clone(), program, sent: 0, cancel: false, until, done: None });
        drop(st);
        // If this fails the reader is about to notice, and sends it again on the next connection. A call
        // that can't be written at all has nothing to wait for.
        if let Err(e) = call_frame(&call) {
            link.calls.lock().unwrap().open.remove(&id);
            return Err(e);
        }
        let _ = link.send(&Message::Call(call));
        Ok(Fiber { link: link.clone(), id })
    }
}

fn call_frame(c: &Call) -> Result<(), String> {
    Message::Call(c.clone()).encode(&protocol::Limits::default()).map(|_| ()).map_err(|e| e.to_string())
}

impl<S: Duplex> Drop for Link<S> {
    fn drop(&mut self) {
        // Fibers hold the link too; the connection ends with the last of them.
        self.0.finish_if_idle(true);
    }
}

impl<S: Duplex> Fiber<S> {
    /// Wait for the call to end. Asking again gives the same answer.
    pub fn join(&self) -> Result<Called, String> {
        let mut st = self.link.calls.lock().unwrap();
        loop {
            let o = &st.open[&self.id];
            if let Some(d) = &o.done {
                return d.clone();
            }
            let left = o.until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                let sent = o.sent;
                st.open.get_mut(&self.id).unwrap().done = Some(Ok(Called { outcome: Outcome::Unknown, sent }));
                continue;
            }
            st = self.link.changed.wait_timeout(st, left).unwrap().0;
        }
    }

    /// Ask the peer to stop it. Join says how it ended: with its answer if that came first.
    pub fn cancel(&self) {
        {
            let mut st = self.link.calls.lock().unwrap();
            let o = st.open.get_mut(&self.id).unwrap();
            if o.done.is_some() {
                return;
            }
            o.cancel = true;
        }
        let _ = self.link.send(&Message::Cancel(self.id));
    }
}

impl<S: Duplex> Drop for Fiber<S> {
    fn drop(&mut self) {
        self.cancel();
        let _ = self.join();
        self.link.calls.lock().unwrap().open.remove(&self.id);
        self.link.finish_if_idle(false);
    }
}

impl<S: Duplex> Shared<S> {
    fn send(&self, m: &Message) -> Result<(), String> {
        let mut tx = self.tx.lock().unwrap();
        let s = tx.as_mut().ok_or("no connection to the receiver")?;
        let r = s.send(m);
        if r.is_err() {
            s.stream.hang_up();
        }
        r
    }

    /// Dial, keep the sending half, and send again whatever is under way.
    fn connect(&self) -> Result<Session<S>, String> {
        let s = (self.dial)()?;
        s.stream.quiet(QUIET_AFTER).map_err(|e| e.to_string())?;
        let (mut tx, rx) = s.split()?;
        // Held together, so a cancel or a call made now goes out either here or after, on the new line.
        let mut line = self.tx.lock().unwrap();
        for o in self.calls.lock().unwrap().open.values().filter(|o| o.done.is_none()) {
            tx.send(&Message::Call(o.call.clone()))?;
            if o.cancel {
                tx.send(&Message::Cancel(o.call.id))?;
            }
        }
        *line = Some(tx);
        Ok(rx)
    }

    /// No more calls: end the connection once none is held.
    fn finish_if_idle(&self, closing: bool) {
        let end = {
            let mut st = self.calls.lock().unwrap();
            if closing {
                st.over.get_or_insert("the link is closed".into());
            }
            st.over.is_some() && st.open.is_empty()
        };
        self.changed.notify_all();
        if end {
            if let Some(s) = &*self.tx.lock().unwrap() {
                s.stream.hang_up();
            }
        }
    }

    fn listen(&self, mut rx: Session<S>) {
        loop {
            let why = loop {
                match rx.recv() {
                    Ok(m) => {
                        if let Err(e) = self.heard(m) {
                            break e;
                        }
                    }
                    Err(e) if e == QUIET && !self.calls.lock().unwrap().waiting() => {}
                    Err(e) => break e,
                }
            };
            rx.stream.hang_up();
            *self.tx.lock().unwrap() = None;
            rx = loop {
                {
                    let mut st = self.calls.lock().unwrap();
                    for o in st.open.values_mut().filter(|o| o.done.is_none() && Instant::now() >= o.until) {
                        o.done = Some(Ok(Called { outcome: Outcome::Unknown, sent: o.sent }));
                    }
                    if !st.waiting() {
                        st.over.get_or_insert(why);
                        drop(st);
                        self.changed.notify_all();
                        return;
                    }
                }
                self.changed.notify_all();
                match self.connect() {
                    Ok(rx) => break rx,
                    Err(_) => std::thread::sleep(REDIAL),
                }
            };
        }
    }

    fn heard(&self, m: Message) -> Result<(), String> {
        let mut st = self.calls.lock().unwrap();
        let answer = match m {
            Message::Hello { .. } => return Ok(()),
            Message::Reserved(id) => {
                st.reserved.push_back(id);
                None
            }
            Message::Need(n) => match st.open.get_mut(&n.id) {
                Some(o) => match supply(&o.program, &n) {
                    Ok(m) => {
                        o.sent += n.hashes.len();
                        Some(m)
                    }
                    Err(e) => {
                        o.done = Some(Err(e));
                        Some(Message::Cancel(n.id))
                    }
                },
                None => return Err("a request for a call not made here".into()),
            },
            Message::Reply(r) => {
                // A second reply, after a reconnection, says the same thing.
                if let Some(o) = st.open.get_mut(&r.id).filter(|o| o.done.is_none()) {
                    o.done = Some(match r.check(&o.call.id, &o.program.signature) {
                        Ok(()) => Ok(Called { outcome: r.outcome, sent: o.sent }),
                        Err(e) => Err(format!("refused the receiver's reply: {e}")),
                    });
                }
                None
            }
            _ => return Err("a frame a caller does not expect".into()),
        };
        drop(st);
        self.changed.notify_all();
        answer.map_or(Ok(()), |m| self.send(&m))
    }

    fn ping(&self) {
        let mut st = self.calls.lock().unwrap();
        while st.over.is_none() || st.waiting() {
            st = self.changed.wait_timeout_while(st, PING, |s| s.over.is_none() || s.waiting()).unwrap().0;
            if st.waiting() {
                drop(st);
                let _ = self.send(&Message::Hello { max_frame: protocol::Limits::default().frame });
                st = self.calls.lock().unwrap();
            }
        }
    }
}
