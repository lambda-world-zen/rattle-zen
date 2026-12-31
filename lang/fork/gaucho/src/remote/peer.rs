// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! The receiver of calls. Each call is a fiber here, started by one connection and owned by none: the
//! ledger (lang/remote/ledger) decides what every event means, under one lock, and this file does what
//! it says. The caller reserves an ID, then sends its call; sending the same call again, on this
//! connection or a new one, attaches to the same fiber or reads its saved outcome, and never starts a
//! second. A call ends with its answer, or is stopped by Cancel, by its deadline, or by its lease when
//! its caller has been gone too long; whichever comes first counts. Cancelled is said only once the
//! program is gone, its clean-ups done and its grants closed; if that takes longer than the clean-up
//! time the program is killed and the outcome is Unknown.
//!
//! For each call the receiver fetches what it lacks by fingerprint into its own verified store,
//! re-verifies the program and re-authorises the call (a cached build included), and only then runs it,
//! sealed, within the receiver's limits.

use super::auth::{random, Duplex, Session, QUIET};
use super::policy::{Open, Policy};
use super::program::{self, Builder, Checked, Program, Shape};
use super::sealed::{Host, Limits, Stop};
use crate::identity::store;
use ledger::{Action, Event, Key, Ledger};
use protocol::{hex, Call, CallId, Grant, Hash, Message, Need, Objects, Outcome, Reply, Signature, Ty, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver as Inbox, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

/// Failure codes in a Failed reply.
pub const REFUSED: u16 = 1;
pub const NOT_BUILT: u16 = 2;
pub const RUN_FAILED: u16 = 3;

/// Calls at once, and reservations and receipts kept.
const RUNNING: usize = 32;
const KEPT: usize = 4096;

/// Milliseconds the receiver gives.
#[derive(Clone, Copy, Debug)]
pub struct Times {
    /// A reservation waits, and a receipt is kept, this long.
    pub retry: u64,
    /// A stopped program may clean up this long.
    pub cleanup: u64,
    /// A call outlives its lost connection this long: its caller may take 3 s to notice and 3 s over a dial
    /// that gets no answer before the one that does.
    pub lease: u64,
    /// A connection with calls under way is lost when nothing comes for this long.
    pub quiet: u64,
}

impl Default for Times {
    fn default() -> Times {
        Times { retry: 60_000, cleanup: 2_000, lease: 8_000, quiet: 4_000 }
    }
}

/// What the receiver did for one call, for its log and for checks.
#[derive(Debug, Clone, PartialEq)]
pub struct Served {
    pub fetched: usize,
    pub built: bool,
    /// What the program wrote to the receiver's log.
    pub notes: Vec<String>,
    pub outcome: Outcome,
}

pub type Log = Arc<dyn Fn(&Call, &Served) + Send + Sync>;

/// A connection's sending side, numbered.
#[derive(Clone)]
struct Line(u64, Arc<dyn Fn(&Message) -> Result<(), String> + Send + Sync>);

impl Line {
    /// A line that can't send is noticed by its reader, which ends the connection.
    fn send(&self, m: Message) {
        let _ = (self.1)(&m);
    }
}

/// Set once the call's program is gone and its grants are closed.
#[derive(Default)]
struct Gone(Mutex<bool>, Condvar);

/// A call under way.
struct Live {
    call: Call,
    line: Option<Line>,
    /// What the caller has been asked for and has not sent yet.
    need: Option<Need>,
    objects: Sender<Objects>,
    stop: Arc<Stop>,
    gone: Arc<Gone>,
    log: Log,
    served: Served,
}

struct State {
    ledger: Ledger,
    live: HashMap<Key, Live>,
}

/// A receiver: its verified object store, its builder, what it lets each peer read, what a call may use.
pub struct Receiver {
    pub objects: PathBuf,
    pub builder: Builder,
    pub policy: Policy,
    pub limits: Limits,
    pub times: Times,
    start: Instant,
    state: Mutex<State>,
    changed: Condvar,
    lines: AtomicU64,
}

/// The program's side of a running call.
struct Desk<'a, 'b> {
    open: &'a Open<'b>,
    receiver: &'a Receiver,
    key: Key,
}

impl Host for Desk<'_, '_> {
    fn read(&mut self, grant: usize, at: u64) -> Result<u16, String> {
        self.open.read(grant, at)
    }
    fn note(&mut self, line: String) {
        self.receiver.serving(self.key, |s| s.notes.push(line));
    }
}

/// Work to do once the state is unlocked: nothing that can wait is done under the lock.
type Then = Option<Box<dyn FnOnce() + Send>>;

impl Receiver {
    pub fn new(objects: PathBuf, builder: Builder, policy: Policy, limits: Limits, times: Times) -> Result<Arc<Receiver>, String> {
        let epoch = u64::from_be_bytes(random()?);
        let ledger = Ledger::new(epoch, KEPT, times.retry, times.cleanup, times.lease, protocol::Limits::default());
        let state = Mutex::new(State { ledger, live: HashMap::new() });
        let r = Arc::new(Receiver { objects, builder, policy, limits, times, start: Instant::now(), state, changed: Condvar::new(), lines: AtomicU64::new(0) });
        let clock = Arc::downgrade(&r);
        std::thread::spawn(move || tick(clock));
        Ok(r)
    }

    fn now(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    /// Calls under way.
    pub fn live(&self) -> usize {
        self.state.lock().unwrap().live.len()
    }

    fn serving(&self, key: Key, f: impl FnOnce(&mut Served)) {
        if let Some(l) = self.state.lock().unwrap().live.get_mut(&key) {
            f(&mut l.served);
        }
    }

    /// What the ledger said, done as far as it can be under the lock.
    fn act(&self, st: &mut State, key: Key, action: Action, line: Option<&Line>) -> Then {
        let mut end = |reply: Reply| {
            let live = st.live.remove(&key);
            let line = live.as_ref().map_or(line.cloned(), |l| l.line.clone());
            (live, move |live: Option<Live>| {
                if let Some(mut l) = live {
                    l.served.outcome = reply.outcome.clone();
                    (l.log)(&l.call, &l.served);
                }
                if let Some(line) = line {
                    line.send(Message::Reply(reply));
                }
            })
        };
        match action {
            Action::Stop => {
                if let Some(l) = st.live.get(&key) {
                    l.stop.ask();
                }
                None
            }
            Action::Reply(reply) => {
                let (live, say) = end(reply);
                Some(Box::new(move || say(live)))
            }
            Action::Kill(reply) => {
                let (live, say) = end(reply);
                if let Some(l) = &live {
                    l.stop.kill();
                }
                // Said once the program is gone. A thread of its own, for the one here may be the program's.
                Some(Box::new(move || {
                    std::thread::spawn(move || {
                        if let Some(l) = &live {
                            let gone = l.gone.0.lock().unwrap();
                            drop(l.gone.1.wait_timeout_while(gone, Duration::from_secs(2), |g| !*g));
                        }
                        say(live);
                    });
                }))
            }
            _ => None,
        }
    }

    /// Tell the ledger. True when the program may start; false also when the event came too late.
    fn event(&self, key: Key, event: Event, line: Option<&Line>) -> bool {
        let (go, then) = {
            let mut st = self.state.lock().unwrap();
            let mut action = st.ledger.event(key, event, self.now());
            if action == Action::Invalid {
                let why = Outcome::Failed(RUN_FAILED, "an answer too large to send".into());
                action = st.ledger.event(key, Event::Finished(why), self.now());
            }
            (action == Action::Execute, self.act(&mut st, key, action, line))
        };
        self.changed.notify_all();
        if let Some(f) = then {
            f();
        }
        go
    }

    fn receive(self: &Arc<Receiver>, peer: Hash, call: Call, line: &Line, log: &Log) {
        let key = (peer, call.id);
        let refused = |why: &str| Some(Message::Reply(Reply { id: call.id, outcome: Outcome::Failed(REFUSED, format!("refused: {why}")) }));
        let (then, say) = {
            let mut st = self.state.lock().unwrap();
            let action = st.ledger.receive(peer, &call, self.now());
            match action {
                Action::Fetch => {
                    let (objects, inbox) = channel();
                    let (stop, gone) = (Arc::new(Stop::default()), Arc::new(Gone::default()));
                    let served = Served { fetched: 0, built: false, notes: Vec::new(), outcome: Outcome::Unknown };
                    let full = st.live.len() >= RUNNING;
                    st.live.insert(key, Live { call: call.clone(), line: Some(line.clone()), need: None, objects, stop: stop.clone(), gone: gone.clone(), log: log.clone(), served });
                    if full {
                        let why = Outcome::Failed(REFUSED, "refused: this receiver runs as many calls as it takes".into());
                        let action = st.ledger.event(key, Event::Finished(why), self.now());
                        (self.act(&mut st, key, action, None), None)
                    } else {
                        let me = self.clone();
                        (Some(Box::new(move || drop(std::thread::spawn(move || me.work(key, call, &stop, &gone, &inbox)))) as Box<dyn FnOnce() + Send>), None)
                    }
                }
                Action::Attached => {
                    let mut again = None;
                    if let Some(l) = st.live.get_mut(&key) {
                        l.line = Some(line.clone());
                        again = l.need.clone().map(Message::Need);
                    }
                    let action = st.ledger.event(key, Event::Reconnected, self.now());
                    (self.act(&mut st, key, action, None), again)
                }
                Action::Reply(r) => (None, Some(Message::Reply(r))),
                Action::Changed => (None, refused("this ID already names another call")),
                _ => (None, refused("the deadline or the input is outside this receiver's range")),
            }
        };
        self.changed.notify_all();
        if let Some(f) = then {
            f();
        }
        if let Some(m) = say {
            line.send(m);
        }
    }

    /// One call, on a thread of its own, from fetching to its end.
    fn work(&self, key: Key, call: Call, stop: &Stop, gone: &Gone, inbox: &Inbox<Objects>) {
        let (outcome, clean) = self.perform(key, &call, stop, inbox);
        *gone.0.lock().unwrap() = true;
        gone.1.notify_all();
        // If a stop came first, the ledger drops the outcome and wants to know only of the clean-up.
        if let Some(o) = outcome {
            self.event(key, Event::Finished(o), None);
        }
        self.event(key, if clean { Event::Cleaned } else { Event::Lost }, None);
    }

    /// The outcome, if it wasn't stopped, and whether nothing of the call is left behind.
    fn perform(&self, key: Key, call: &Call, stop: &Stop, inbox: &Inbox<Objects>) -> (Option<Outcome>, bool) {
        let failed = |code: u16, why: String| (Some(Outcome::Failed(code, why)), true);
        let refused = |why: String| failed(REFUSED, format!("refused: {why}"));
        let mut open = match self.policy.admit(key.0, call) {
            Ok(o) => o,
            Err(why) => return refused(why),
        };
        let (entry, texts, shape, sig) = match self.prepare(key, call, stop, inbox) {
            Ok(p) => p,
            Err(why) => return refused(why),
        };
        // The ledger keeps the call's own time and stops us then. This is for a ledger that doesn't.
        let late = Instant::now() + Duration::from_millis(call.remaining_ms + self.times.cleanup + 1000);
        let app = match self.builder.build(&call.root, &entry, &texts, shape, &sig, late, stop) {
            Ok((app, built)) => {
                self.serving(key, |s| s.built = built);
                app
            }
            Err(e) => return failed(NOT_BUILT, e),
        };
        if let Err(why) = open.issue() {
            return refused(why);
        }
        if !self.event(key, Event::Ready, None) {
            return (None, true);
        }
        let mut desk = Desk { open: &open, receiver: self, key };
        match program::run(&app, &call.input, &sig.output, shape.fiber, late, self.limits, stop, &mut desk) {
            Ok(Some(v)) => (Some(Outcome::Ok(sig.output.clone(), v)), true),
            Ok(None) => (None, true),
            Err(e) => (Some(Outcome::Failed(RUN_FAILED, e)), !(shape.fiber && stop.asked())),
        }
    }

    fn local(&self, h: &Hash) -> Result<Option<Vec<u8>>, String> {
        match store::read(&self.objects, &hex(h)) {
            Ok(b) => Ok(Some(b)),
            Err(store::Refusal::Missing(_)) => Ok(None),
            Err(r) => Err(r.to_string()),
        }
    }

    /// Ask the caller for `hashes` and keep each verified object. If the caller comes back on another
    /// connection meanwhile, `receive` asks again there.
    fn fetch(&self, key: Key, mut hashes: Vec<Hash>, stop: &Stop, inbox: &Inbox<Objects>) -> Result<(), String> {
        hashes.sort();
        hashes.dedup();
        if hashes.is_empty() {
            return Ok(());
        }
        let need = Need { id: key.1, hashes };
        let line = {
            let mut st = self.state.lock().unwrap();
            let l = st.live.get_mut(&key).ok_or("the call is over")?;
            l.need = Some(need.clone());
            l.line.clone()
        };
        if let Some(l) = line {
            l.send(Message::Need(need.clone()));
        }
        let o = loop {
            match inbox.recv_timeout(Duration::from_millis(5)) {
                Ok(o) => break o,
                Err(RecvTimeoutError::Timeout) if !stop.asked() => {}
                Err(_) => return Err("stopped while fetching".into()),
            }
        };
        o.check(&need).map_err(|r| r.to_string())?;
        for (_, bytes) in &o.objects {
            store::put(&self.objects, bytes).map_err(|r| r.to_string())?;
        }
        self.serving(key, |s| s.fetched += o.objects.len());
        Ok(())
    }

    /// Everything before building: objects present and verified, the program checked, the call authorised.
    fn prepare(&self, key: Key, call: &Call, stop: &Stop, inbox: &Inbox<Objects>) -> Result<(String, Vec<String>, Shape, Signature), String> {
        let wire = protocol::Limits::default();
        if self.local(&call.root)?.is_none() {
            self.fetch(key, vec![call.root], stop, inbox)?;
        }
        let root = self.local(&call.root)?.ok_or("the root object did not arrive")?;
        let r = program::parse_root(&root, wire.objects)?;
        let mut missing = Vec::new();
        for h in &r.sources {
            if self.local(h)?.is_none() {
                missing.push(*h);
            }
        }
        self.fetch(key, missing, stop, inbox)?;
        let mut texts = Vec::new();
        for h in &r.sources {
            texts.push(program::source_text(&self.local(h)?.ok_or("a source object did not arrive")?)?);
        }
        let Checked { identity, shape, input, output } = program::verify(&r.entry, &texts).map_err(|e| format!("the program does not check here: {e}"))?;
        if identity != r.identity {
            return Err(format!("{} here is #{}, not the #{} its root claims", r.entry, &identity[..16], &r.identity[..16]));
        }
        let sig = Signature { root: call.root, signature: program::signature_hash(shape, &input, &output), input, output };
        call.check(&sig, &wire).map_err(|e| e.to_string())?;
        if call.grants.len() != shape.reads {
            return Err(format!("{} reads {} objects and the call grants {}", r.entry, shape.reads, call.grants.len()));
        }
        Ok((r.entry, texts, shape, sig))
    }

    /// Serve one connection until its caller hangs up, goes quiet or breaks a rule (Err). Its calls go
    /// on for their lease. `log` gets each call that ends, before its caller hears of it.
    pub fn serve<S: Duplex>(self: &Arc<Receiver>, s: Session<S>, log: Log) -> Result<(), String> {
        let peer = s.peer;
        s.stream.quiet(Duration::from_millis(self.times.quiet)).map_err(|e| e.to_string())?;
        let (tx, mut rx) = s.split()?;
        let tx = Mutex::new(tx);
        let id = self.lines.fetch_add(1, SeqCst);
        let line = Line(id, Arc::new(move |m| tx.lock().unwrap().send(m)));
        let mine = |l: &Live| l.line.as_ref().is_some_and(|x| x.0 == id);
        let mut idle = 0;
        let ended = loop {
            let m = match rx.recv() {
                Ok(m) => m,
                Err(e) if e == QUIET => {
                    idle += self.times.quiet;
                    if idle >= 60_000 || self.state.lock().unwrap().live.values().any(mine) {
                        break Ok(());
                    }
                    continue;
                }
                Err(e) if e.contains("UnexpectedEof") || e.contains("unexpected end of file") || e.contains("failed to fill whole buffer") => break Ok(()),
                Err(e) => break Err(e),
            };
            idle = 0;
            match m {
                // The caller's sign of life, given back so it knows of ours.
                Message::Hello { max_frame } => line.send(Message::Hello { max_frame }),
                Message::Reserve => {
                    let id = self.state.lock().unwrap().ledger.reserve(peer, self.now());
                    line.send(Message::Reserved(id));
                }
                Message::Call(c) => self.receive(peer, c, &line, &log),
                Message::Cancel(id) => drop(self.event((peer, id), Event::Cancel, Some(&line))),
                Message::Objects(o) => {
                    if let Some(l) = self.state.lock().unwrap().live.get_mut(&(peer, o.id)) {
                        // One answer to one request; a second, after a reconnection, is dropped.
                        if l.need.take().is_some() {
                            let _ = l.objects.send(o);
                        }
                    }
                }
                _ => break Err("a frame a receiver does not expect".into()),
            }
        };
        rx.stream.hang_up();
        let left: Vec<Key> = {
            let mut st = self.state.lock().unwrap();
            st.live.iter_mut().filter(|(_, l)| mine(l)).map(|(k, l)| { l.line = None; *k }).collect()
        };
        for k in left {
            self.event(k, Event::Disconnected, None);
        }
        ended
    }
}

/// The receiver's clock: wakes the ledger when a call is due.
fn tick(receiver: Weak<Receiver>) {
    loop {
        let Some(r) = receiver.upgrade() else { return };
        let due = {
            let st = r.state.lock().unwrap();
            let now = r.now();
            let next = st.ledger.next_due();
            match next {
                Some((at, key)) if at <= now => Some(key),
                _ => {
                    let wait = next.map_or(100, |(at, _)| (at - now).min(100));
                    drop(r.changed.wait_timeout(st, Duration::from_millis(wait)));
                    None
                }
            }
        };
        if let Some(key) = due {
            r.event(key, Event::Poll, None);
        }
    }
}

/// The caller's result: the reply's outcome and how many objects it served.
#[derive(Debug, Clone, PartialEq)]
pub struct Called {
    pub outcome: Outcome,
    pub sent: usize,
}

/// What a request for objects gets: exactly those, if the call's program has them all.
pub fn supply(program: &Program, n: &Need) -> Result<Message, String> {
    let approved: Vec<Hash> = program.objects.iter().map(|(h, _)| *h).collect();
    n.check(&n.id, &approved).map_err(|r| format!("refused the receiver's request: {r}"))?;
    let objects = n.hashes.iter().map(|h| (*h, program.objects.iter().find(|(k, _)| k == h).unwrap().1.clone())).collect();
    Ok(Message::Objects(Objects { id: n.id, objects }))
}

/// Call `program` with `input` on the session's peer and wait, with nothing else on the session.
/// `caller::Link` runs many calls on one connection, can cancel them and survives losing it.
pub fn call<S: Read + Write>(s: &mut Session<S>, program: &Program, grants: Vec<Grant>, input: Value, ms: u64) -> Result<Called, String> {
    let c = Call {
        id: [0; 16],
        root: program.root,
        signature: program.signature.signature,
        remaining_ms: ms,
        grants,
        ty: program.signature.input.clone(),
        input,
    };
    call_with(s, program, c)
}

/// The same with a call made by hand, so a check can send what an honest caller never would.
pub fn call_with<S: Read + Write>(s: &mut Session<S>, program: &Program, mut c: Call) -> Result<Called, String> {
    c.id = reserve(s)?;
    s.send(&Message::Call(c.clone()))?;
    let mut sent = 0;
    loop {
        match s.recv()? {
            Message::Need(n) if n.id == c.id => {
                s.send(&supply(program, &n)?)?;
                sent += n.hashes.len();
            }
            Message::Reply(r) => {
                r.check(&c.id, &program.signature).map_err(|e| format!("refused the receiver's reply: {e}"))?;
                return Ok(Called { outcome: r.outcome, sent });
            }
            _ => return Err("a frame a caller does not expect".into()),
        }
    }
}

pub fn reserve<S: Read + Write>(s: &mut Session<S>) -> Result<CallId, String> {
    s.send(&Message::Reserve)?;
    match s.recv()? {
        Message::Reserved(id) => id.ok_or("the receiver is full".into()),
        _ => Err("a frame a caller does not expect".into()),
    }
}

/// A read granted on the command line: OBJECT:BYTES:MS.
pub fn grant(word: &str) -> Result<Grant, String> {
    let bad = || format!("{word} is not a grant (OBJECT:BYTES:MS)");
    let p: Vec<&str> = word.split(':').collect();
    let [object, bytes, ms] = p.as_slice() else { return Err(bad()) };
    let object = super::auth::unhex(object).ok_or_else(bad)?;
    Ok(Grant { kind: 1, object, max_bytes: bytes.parse().map_err(|_| bad())?, ms: ms.parse().map_err(|_| bad())? })
}

/// An input from command-line words, by the entry's input type.
pub fn input(t: &Ty, words: &[String]) -> Result<Value, String> {
    let one = |t: &Ty, w: &str| match t {
        Ty::Nat => w.parse().map(Value::Nat).map_err(|_| format!("{w} is not a Nat")),
        _ => Ok(Value::Text(w.to_string())),
    };
    match (t, words) {
        (Ty::Pair(a, b), [x, y]) => Ok(Value::Pair(Box::new(one(&**a, x.as_str())?), Box::new(one(&**b, y.as_str())?))),
        (Ty::Pair(..), _) => Err("this entry takes two inputs".into()),
        (t, [x]) => one(t, x.as_str()),
        _ => Err("this entry takes one input".into()),
    }
}

pub fn show(v: &Value) -> String {
    match v {
        Value::Nat(n) => n.to_string(),
        Value::Text(t) => format!("{t:?}"),
        other => format!("{other:?}"),
    }
}
