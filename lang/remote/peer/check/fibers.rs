// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Calls as fibers: how each one ends when it is joined, cancelled, late, cut off, repeated or refused
//! a read, and that whatever it held is given back exactly once.

use crate::remote::auth::{self, Duplex, Keys, Session};
use crate::remote::caller::{Fiber, Link, QUIET_AFTER};
use crate::remote::peer::{self, Called, Receiver, Served};
use crate::remote::program::{self, Program};
use crate::remote::{policy, sealed};
use protocol::{Call, CallId, Grant, Limits, Message, Outcome, Ty, Value};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Ended = Arc<Mutex<Vec<(CallId, Served)>>>;

/// A receiver any number of connections can be opened to, each cut by its own handle.
#[derive(Clone)]
struct World {
    r: Arc<Receiver>,
    ka: Keys,
    kb: Keys,
    ended: Ended,
    cuts: Arc<Mutex<Vec<UnixStream>>>,
}

impl World {
    fn new(r: &Arc<Receiver>, ka: &Keys, kb: &Keys) -> World {
        World { r: r.clone(), ka: ka.clone(), kb: kb.clone(), ended: Ended::default(), cuts: Arc::default() }
    }
    fn dial(&self) -> Result<Session<UnixStream>, String> {
        let (x, y) = UnixStream::pair().unwrap();
        self.cuts.lock().unwrap().push(y.try_clone().unwrap());
        let (r, kb, ended) = (self.r.clone(), self.kb.clone(), self.ended.clone());
        std::thread::spawn(move || {
            let s = auth::accept(x, &kb, Limits::default()).unwrap();
            let _ = r.serve(s, Arc::new(move |c: &Call, d: &Served| ended.lock().unwrap().push((c.id, d.clone()))));
        });
        auth::connect(y, &self.ka, &self.kb.me, Limits::default())
    }
    fn link(&self) -> Link<UnixStream> {
        let w = self.clone();
        Link::open(move || w.dial()).unwrap()
    }
    fn cut(&self) {
        for s in self.cuts.lock().unwrap().drain(..) {
            s.hang_up();
        }
    }
    /// The only call that ended since the last look.
    fn one(&self) -> Served {
        let mut e = self.ended.lock().unwrap();
        assert_eq!(e.len(), 1, "{e:?}");
        e.pop().unwrap().1
    }
    fn wait_ended(&self, n: usize) -> u128 {
        let t = Instant::now();
        while self.ended.lock().unwrap().len() < n {
            assert!(t.elapsed() < Duration::from_secs(20), "a call never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        t.elapsed().as_millis()
    }
}

const BOTH: [&str; 4] = ["outer acquired", "inner acquired", "inner released", "outer released"];

fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn two(a: u64, b: u64) -> Value {
    Value::Pair(Box::new(Value::Nat(a)), Box::new(Value::Nat(b)))
}

fn ended(f: &Fiber<UnixStream>) -> Outcome {
    f.join().unwrap().outcome
}

fn sorted(s: &Served) -> Vec<String> {
    let mut n = s.notes.clone();
    n.sort();
    n
}

pub fn check(rb: &Arc<Receiver>, ka: &Keys, kb: &Keys, fixtures: &Path, receiver: &dyn Fn(sealed::Limits, u64) -> Arc<Receiver>) {
    let lang = fixtures.join("../../../..");
    let read = |p: &str| std::fs::read_to_string(lang.join(p)).unwrap();
    let publish = |own: String, entry: &str| -> Arc<Program> {
        Arc::new(program::publish(&[own], entry).unwrap())
    };
    let held = publish(read("examples/remote/held.gh"), "held");
    let own = std::fs::read_to_string(fixtures.join("fibers.gh")).unwrap();
    let nat = |n: u64| Outcome::Ok(Ty::Nat, Value::Nat(n));
    let w = World::new(rb, ka, kb);
    let link = w.link();
    let start = |p: &Arc<Program>, v: Value, ms: u64| link.start(p.clone(), vec![], v, ms).unwrap();

    // Joined.
    let f = start(&held, two(20, 21), 60_000);
    assert_eq!(f.join(), Ok(Called { outcome: nat(42), sent: 2 }));
    let s = w.one();
    assert_eq!((s.notes.clone(), s.built), (BOTH.map(String::from).to_vec(), true));
    f.cancel();
    assert_eq!(ended(&f), nat(42));
    let greet = publish(own.clone(), "greet");
    assert_eq!(ended(&start(&greet, Value::Text("Mendoza".into()), 60_000)), Outcome::Ok(Ty::Text, Value::Text("hola, Mendoza".into())));
    w.one();
    println!("fiber: held 21 = 42, both things released once, inner first; cancelling it afterwards changes nothing");

    // Beside all the rest, as it takes ten seconds.
    let late = {
        let (w, held) = (World::new(&receiver(sealed::Limits::default(), 0), ka, kb), held.clone());
        std::thread::spawn(move || deaf(&w, &held))
    };

    // Twenty at once on one connection.
    let t = Instant::now();
    let many: Vec<_> = (0..20).map(|n| start(&held, two(300, n), 60_000)).collect();
    for (n, f) in many.iter().enumerate() {
        assert_eq!(ended(f), nat(2 * n as u64));
    }
    let took = t.elapsed().as_millis();
    assert!(took < 5000, "{took}");
    assert!(w.ended.lock().unwrap().drain(..).all(|(_, s)| s.notes == BOTH));
    println!("fiber: twenty of 300 ms at once on one connection end in {took} ms, each with its own answer");

    // Cancelled, three times over; dropped.
    let f = start(&held, two(50_000, 1), 60_000);
    pause(500);
    let t = Instant::now();
    f.cancel();
    f.cancel();
    f.cancel();
    assert_eq!(ended(&f), Outcome::Cancelled);
    let took = t.elapsed().as_millis();
    let s = w.one();
    assert_eq!((s.outcome, s.notes), (Outcome::Cancelled, BOTH.map(String::from).to_vec()));
    assert!(took < 1000, "{took}");
    let f = start(&held, two(50_000, 1), 60_000);
    pause(500);
    drop(f);
    assert_eq!(w.one().notes, BOTH);
    println!("cancel: three cancels release both things once and answer Cancelled in {took} ms; leaving the scope does the same");

    // Clean-up that takes long, takes too long, or is broken off.
    let slow = publish(own.clone(), "slow");
    let f = start(&slow, Value::Nat(300), 60_000);
    let app = rb.builder.cache.join(protocol::hex(&rb.builder.key(&slow.root))).join("app");
    while !app.is_file() {
        pause(5);
    }
    pause(500);
    f.cancel();
    assert_eq!(ended(&f), Outcome::Cancelled);
    assert_eq!(w.one().notes, ["cleaning", "cleaned"]);
    let cancel_slow = |kill: bool| {
        let f = start(&slow, Value::Nat(50_000), 60_000);
        pause(500);
        let t = Instant::now();
        f.cancel();
        if kill {
            pause(300);
            assert!(std::process::Command::new("pkill").args(["-9", "-f", app.to_str().unwrap()]).status().unwrap().success());
        }
        assert_eq!(ended(&f), Outcome::Unknown);
        assert_eq!(w.one().notes, ["cleaning"]);
        t.elapsed().as_millis()
    };
    let broken = cancel_slow(true);
    let took = cancel_slow(false);
    assert!((300..1000).contains(&broken) && (1500..4000).contains(&took), "{broken} {took}");
    println!("clean-up: 300 ms of it is waited for; killed from outside in its middle ({broken} ms), or by the receiver after {took} ms, the call is Unknown");

    // Its deadline.
    let t = Instant::now();
    assert_eq!(ended(&start(&held, two(50_000, 1), 700)), Outcome::Cancelled);
    let took = t.elapsed().as_millis();
    assert_eq!(w.one().notes, BOTH);
    assert!((700..2000).contains(&took), "{took}");
    println!("deadline: a call given 700 ms is cancelled after {took} ms with both things released");

    // What it started itself.
    let pair = publish(own.clone(), "pair");
    assert_eq!(ended(&start(&pair, Value::Nat(1), 60_000)), nat(3));
    w.one();
    let f = start(&pair, Value::Nat(50_000), 60_000);
    pause(500);
    f.cancel();
    assert_eq!(ended(&f), Outcome::Cancelled);
    assert_eq!(sorted(&w.one()), ["left acquired", "left released", "right acquired", "right released"]);
    let leave = publish(own.clone(), "leave");
    let all = ["child acquired", "child released", "grandchild acquired", "grandchild released"];
    assert_eq!(ended(&start(&leave, Value::Nat(200), 60_000)), nat(5));
    assert_eq!(sorted(&w.one()), all);
    let f = start(&leave, Value::Nat(50_000), 60_000);
    pause(500);
    f.cancel();
    assert_eq!(ended(&f), Outcome::Cancelled);
    assert_eq!(sorted(&w.one()), all);
    println!("children: both sides of a pair, and a child and grandchild nobody joined, release once when the call is cancelled or ends");

    // A read refused while it holds something.
    let reads = publish(own.clone(), "reads");
    let object = policy::allow(&rb_allow(fixtures, rb), &ka.me, &[7u8; 100], 1000, 20_000).unwrap();
    let grant = |max_bytes: u32| vec![Grant { kind: 1, object, max_bytes, ms: 60_000 }];
    let file = ["file acquired", "file released"];
    assert_eq!(ended(&link.start(reads.clone(), grant(1000), Value::Nat(0), 60_000).unwrap()), nat(700));
    assert_eq!(w.one().notes, file);
    match ended(&link.start(reads, grant(50), Value::Nat(0), 60_000).unwrap()) {
        Outcome::Failed(peer::RUN_FAILED, e) if e == "read refused: more bytes than granted" => {}
        o => panic!("{o:?}"),
    }
    assert_eq!(w.one().notes, file);
    println!("failure: a read past the grant fails the call, after what it held was released once");

    // Completion against cancellation.
    let (mut won, mut lost) = (0, 0);
    for i in 0..60 {
        let f = start(&held, two(20, 21), 60_000);
        pause(20 + i);
        f.cancel();
        let o = ended(&f);
        let s = w.one();
        assert_eq!(s.outcome, o);
        // Stopped before it took anything, or everything taken given back.
        let whole = [&BOTH[..], &[BOTH[0], BOTH[3]], &[]];
        assert!(whole.iter().any(|h| s.notes == *h), "{:?}", s.notes);
        match o {
            Outcome::Cancelled => lost += 1,
            o => {
                assert_eq!((o, s.notes.len()), (nat(42), 4));
                won += 1
            }
        }
    }
    println!("race: of 60 calls cancelled about when they end {won} answered and {lost} were cancelled, all released once, both sides agreeing");

    // The connection lost under a call, and found again.
    let f = start(&held, two(1500, 21), 60_000);
    pause(500);
    w.cut();
    pause(300);
    w.cut();
    assert_eq!(ended(&f), nat(42));
    assert_eq!(w.one().notes, BOTH);
    println!("reconnect: a call whose connection is cut twice answers 42, run once");
    drop(f);
    drop(link);

    // Lost and not found again.
    let raw = |w: &World, ms: u64, n: u64| {
        let mut s = w.dial().unwrap();
        let sig = &held.signature;
        let c = Call { id: peer::reserve(&mut s).unwrap(), root: held.root, signature: sig.signature, remaining_ms: 60_000, grants: vec![], ty: sig.input.clone(), input: two(ms, n) };
        s.send(&Message::Call(c.clone())).unwrap();
        (s, c)
    };
    let (_s, c) = raw(&w, 50_000, 1);
    pause(500);
    w.cut();
    let took = w.wait_ended(1);
    let s = w.one();
    assert_eq!((s.outcome, s.notes), (Outcome::Cancelled, BOTH.map(String::from).to_vec()));
    assert!((900..3000).contains(&took), "{took}");
    let reply = |s: &mut Session<UnixStream>| match s.recv().unwrap() {
        Message::Reply(r) => r.outcome,
        m => panic!("{m:?}"),
    };
    let mut back = w.dial().unwrap();
    back.send(&Message::Call(c.clone())).unwrap();
    assert_eq!(reply(&mut back), Outcome::Cancelled);
    println!("disconnect: a caller gone for good has its call cancelled after {took} ms (lease 1000), both things released; coming back later it reads that");

    // A line that is still open but silent, as when a Mac sleeps or its network goes: the link's own signs of
    // life keep a call, and a caller that gives none is taken for lost.
    let q = World::new(&receiver(sealed::Limits::default(), 1500), ka, kb);
    let alive = q.link();
    assert_eq!(ended(&alive.start(held.clone(), vec![], two(3500, 21), 60_000).unwrap()), nat(42));
    q.one();
    let (mut s, _) = raw(&q, 50_000, 1);
    let took = q.wait_ended(1);
    assert_eq!(q.one().notes, BOTH);
    assert!((2400..5000).contains(&took), "{took}");
    assert!(s.recv().is_err());
    drop(alive);
    println!("silence: a call is kept past 3 s by its caller's signs of life; without them it is cancelled after {took} ms (silence 1500, lease 1000)");

    // The same call again and again.
    let (mut first, c) = raw(&w, 600, 21);
    std::thread::scope(|sc| {
        for _ in 0..20 {
            sc.spawn(|| {
                let mut s = w.dial().unwrap();
                for _ in 0..5 {
                    s.send(&Message::Call(c.clone())).unwrap();
                }
                s.send(&Message::Hello { max_frame: 1 }).unwrap();
                // Ends with the last connection to attach; the others read the receipt.
                pause(1500);
                s.send(&Message::Call(c.clone())).unwrap();
                loop {
                    match s.recv().unwrap() {
                        Message::Hello { .. } => {}
                        Message::Reply(r) => break assert_eq!(r.outcome, nat(42)),
                        m => panic!("{m:?}"),
                    }
                }
            });
        }
    });
    let mut other = c.clone();
    other.input = two(600, 22);
    first.send(&Message::Call(other)).unwrap();
    assert_eq!(reply(&mut first), Outcome::Failed(peer::REFUSED, "refused: this ID already names another call".into()));
    assert_eq!(w.one().notes, BOTH);
    let mut never = c.clone();
    never.id = [9; 16];
    first.send(&Message::Call(never)).unwrap();
    assert_eq!(reply(&mut first), Outcome::Unknown);
    let after = World::new(&receiver(sealed::Limits::default(), 60_000), ka, kb);
    let mut s = after.dial().unwrap();
    s.send(&Message::Call(c)).unwrap();
    assert_eq!(reply(&mut s), Outcome::Unknown);
    assert!(after.ended.lock().unwrap().is_empty());
    println!("repeats: 121 copies of one call on 21 connections run it once; changed, never reserved, or sent to a restarted receiver it runs nothing");

    let took = late.join().unwrap();
    println!("deaf line: the receiver sees the line end, the caller only hears nothing, and its next dial gets no answer: found again after {took} ms with the times both sides really use, the call answers 42, run once");

    // Limits hold for fibers as well.
    let tight = World::new(&receiver(sealed::Limits { cpu_ms: 10_000, memory_mib: 512, output: 1000 }, 60_000), ka, kb);
    let chatty = publish(own, "chatty");
    match ended(&tight.link().start(chatty, vec![], Value::Text("ja".into()), 60_000).unwrap()) {
        Outcome::Failed(peer::RUN_FAILED, e) if e == "stopped at its output limit" => {}
        o => panic!("{o:?}"),
    }
    assert_eq!(tight.one().notes.len(), 500);
    assert_eq!((rb.live(), w.ended.lock().unwrap().len()), (0, 0));
    println!("limits: a program that never stops writing to the log is stopped at 1000 bytes; no call is left");
}

/// A line that ends for the receiver only, then a dial nobody answers, then a good one.
fn deaf(w: &World, held: &Arc<Program>) -> u128 {
    let (world, dials, middle) = (w.clone(), Mutex::new(Vec::new()), Arc::new(Mutex::new(None)));
    let far = middle.clone();
    let link = Link::open(move || {
        let mut dials = dials.lock().unwrap();
        dials.push(Instant::now());
        if dials.len() > 2 {
            return world.dial();
        }
        let (near, a) = UnixStream::pair().unwrap();
        near.quiet(QUIET_AFTER).unwrap();
        if dials.len() == 1 {
            let (b, end) = UnixStream::pair().unwrap();
            for (mut from, mut to) in [(a.twin().unwrap(), b.twin().unwrap()), (b.twin().unwrap(), a.twin().unwrap())] {
                std::thread::spawn(move || std::io::copy(&mut from, &mut to));
            }
            *far.lock().unwrap() = Some((b, vec![a]));
            let (r, kb, ended) = (world.r.clone(), world.kb.clone(), world.ended.clone());
            std::thread::spawn(move || {
                let s = auth::accept(end, &kb, Limits::default()).unwrap();
                let _ = r.serve(s, Arc::new(move |c: &Call, d: &Served| ended.lock().unwrap().push((c.id, d.clone()))));
            });
        } else {
            far.lock().unwrap().as_mut().unwrap().1.push(a);
        }
        auth::connect(near, &world.ka, &world.kb.me, Limits::default())
    })
    .unwrap();
    // Built first, so that the wait below is all running.
    assert_eq!(ended(&link.start(held.clone(), vec![], two(0, 1), 60_000).unwrap()), Outcome::Ok(Ty::Nat, Value::Nat(2)));
    w.one();
    let f = link.start(held.clone(), vec![], two(9000, 21), 60_000).unwrap();
    pause(1000);
    let cut = Instant::now();
    middle.lock().unwrap().as_ref().unwrap().0.hang_up();
    while w.cuts.lock().unwrap().is_empty() {
        assert!(cut.elapsed() < Duration::from_secs(20), "never dialled again");
        pause(5);
    }
    let took = cut.elapsed().as_millis();
    assert_eq!(ended(&f), Outcome::Ok(Ty::Nat, Value::Nat(42)));
    assert_eq!(w.one().notes, BOTH);
    assert!(took > 4000, "both waits were to be seen: {took}");
    took
}

fn rb_allow(_: &Path, r: &Receiver) -> std::path::PathBuf {
    r.objects.parent().unwrap().join("allow")
}
