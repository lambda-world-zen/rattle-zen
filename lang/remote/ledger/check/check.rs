//! The receiver ledger, step by step and under threads. Every check states
//! the exact action expected, so a changed rule shows at its line.
use ledger::{Action, Event, Ledger};
use protocol::{Call, CallId, Hash, Limits, Outcome, Reply, Ty, Value};
use std::sync::{Barrier, Mutex};
use std::thread::scope;

const RETRY: u64 = 50;
const CLEANUP: u64 = 10;
const LEASE: u64 = 130;

fn ledger(capacity: usize) -> Ledger {
    Ledger::new(7, capacity, RETRY, CLEANUP, LEASE, Limits::default())
}
fn call(id: CallId, ms: u64, n: u64) -> Call {
    Call { id, root: [0; 32], signature: [0; 32], remaining_ms: ms, grants: vec![], ty: Ty::Nat, input: Value::Nat(n) }
}
fn ok(n: u64) -> Outcome {
    Outcome::Ok(Ty::Nat, Value::Nat(n))
}
fn reply(id: CallId, outcome: Outcome) -> Action {
    Action::Reply(Reply { id, outcome })
}
fn peer(n: u8) -> Hash {
    [n; 32]
}

/// A reserved call received and fetched at `now`, its key returned.
fn started(l: &mut Ledger, p: Hash, ms: u64, now: u64) -> (Hash, CallId) {
    let id = l.reserve(p, now).expect("room");
    assert_eq!(l.receive(p, &call(id, ms, 1), now), Action::Fetch);
    (p, id)
}
fn running(l: &mut Ledger, p: Hash, ms: u64, now: u64) -> (Hash, CallId) {
    let k = started(l, p, ms, now);
    assert_eq!(l.event(k, Event::Ready, now), Action::Execute);
    k
}

fn retries_and_changes() {
    let mut l = ledger(8);
    let p = peer(1);
    let id = l.reserve(p, 0).unwrap();
    let c = call(id, 100, 1);
    assert_eq!(l.receive(p, &c, 0), Action::Fetch);
    assert_eq!(l.receive(p, &c, 1), Action::Attached);
    assert_eq!(l.receive(p, &call(id, 100, 2), 1), Action::Changed);
    assert_eq!(l.receive(p, &call(id, 99, 1), 1), Action::Changed);
    // Another peer cannot use this id, nor can anyone use an id never issued.
    assert_eq!(l.receive(peer(2), &c, 1), reply(id, Outcome::Unknown));
    assert_eq!(l.receive(p, &call([9; 16], 100, 1), 1), reply([9; 16], Outcome::Unknown));
    // Deadlines outside the receiver's range are refused before any fetch.
    let z = l.reserve(p, 0).unwrap();
    assert_eq!(l.receive(p, &call(z, 0, 1), 0), Action::Invalid);
    assert_eq!(l.receive(p, &call(z, 60_001, 1), 0), Action::Invalid);
    assert_eq!(l.receive(p, &call(z, 60_000, 1), 0), Action::Fetch);
    // Ids rise within a boot and differ between boots.
    let a = l.reserve(p, 0).unwrap();
    let b = l.reserve(p, 0).unwrap();
    assert!(a < b);
    let other = Ledger::new(8, 8, RETRY, CLEANUP, LEASE, Limits::default()).reserve(p, 0).unwrap();
    assert_ne!(other[..8], a[..8]);
    println!("retries: attached, changed and foreign calls as expected");
}

/// Both winners of every race the supervisor can produce, in fixed order.
fn winners() {
    // Result first, cancel second: the result stands.
    let mut l = ledger(8);
    let k = running(&mut l, peer(1), 100, 0);
    assert_eq!(l.event(k, Event::Finished(ok(42)), 5), reply(k.1, ok(42)));
    assert_eq!(l.event(k, Event::Cancel, 6), Action::Idle);
    assert_eq!(l.receive(k.0, &call(k.1, 100, 1), 7), reply(k.1, ok(42)));

    // Cancel first, result second: the result is dropped, Cancelled only after cleanup.
    let k = running(&mut l, peer(2), 100, 0);
    assert_eq!(l.event(k, Event::Cancel, 5), Action::Stop);
    assert_eq!(l.event(k, Event::Finished(ok(42)), 6), Action::Idle);
    assert_eq!(l.receive(k.0, &call(k.1, 100, 1), 7), Action::Attached);
    assert_eq!(l.event(k, Event::Cleaned, 8), reply(k.1, Outcome::Cancelled));
    assert_eq!(l.receive(k.0, &call(k.1, 100, 1), 9), reply(k.1, Outcome::Cancelled));

    // Cancel during fetch: a late Ready starts nothing.
    let k = started(&mut l, peer(3), 100, 0);
    assert_eq!(l.event(k, Event::Cancel, 5), Action::Stop);
    assert_eq!(l.event(k, Event::Ready, 6), Action::Idle);
    assert_eq!(l.event(k, Event::Cleaned, 7), reply(k.1, Outcome::Cancelled));

    // Deadline against a result arriving at the same moment: time wins.
    let k = running(&mut l, peer(4), 100, 0);
    assert_eq!(l.event(k, Event::Finished(ok(1)), 100), Action::Stop);
    // Deadline against a late Ready: time wins, and cleanup counts from the
    // deadline, not from when the late event was seen.
    let k = started(&mut l, peer(5), 100, 0);
    assert_eq!(l.event(k, Event::Ready, 105), Action::Stop);
    assert_eq!(l.event(k, Event::Poll, 109), Action::Idle);
    assert_eq!(l.event(k, Event::Poll, 110), Action::Kill(Reply { id: k.1, outcome: Outcome::Unknown }));

    // Disconnect, then reconnect in time: the call runs on.
    let k = running(&mut l, peer(6), 1000, 0);
    assert_eq!(l.event(k, Event::Disconnected, 10), Action::Idle);
    assert_eq!(l.event(k, Event::Reconnected, 139), Action::Idle);
    assert_eq!(l.event(k, Event::Finished(ok(6)), 200), reply(k.1, ok(6)));
    // Reconnect too late: the lease has run out and the call stops.
    let k = running(&mut l, peer(7), 1000, 0);
    assert_eq!(l.event(k, Event::Disconnected, 10), Action::Idle);
    assert_eq!(l.event(k, Event::Reconnected, 140), Action::Stop);
    // A second disconnect does not extend the first lease.
    let k = running(&mut l, peer(8), 1000, 0);
    assert_eq!(l.event(k, Event::Disconnected, 10), Action::Idle);
    assert_eq!(l.event(k, Event::Disconnected, 100), Action::Idle);
    assert_eq!(l.event(k, Event::Poll, 140), Action::Stop);
    println!("winners: result/cancel both orders, fetch cancel, deadline, lease as expected");
}

fn stopping() {
    let mut l = ledger(8);
    // Repeated cancels never extend cleanup; cleanup timeout kills with Unknown.
    let k = running(&mut l, peer(1), 1000, 0);
    assert_eq!(l.event(k, Event::Cancel, 20), Action::Stop);
    assert_eq!(l.next_due(), Some((30, k)));
    assert_eq!(l.event(k, Event::Cancel, 29), Action::Idle);
    assert_eq!(l.next_due(), Some((30, k)));
    assert_eq!(l.event(k, Event::Poll, 30), Action::Kill(Reply { id: k.1, outcome: Outcome::Unknown }));
    assert_eq!(l.event(k, Event::Cleaned, 31), Action::Idle);
    assert_eq!(l.receive(k.0, &call(k.1, 1000, 1), 31), reply(k.1, Outcome::Unknown));
    // A lost worker answers Unknown, running or stopping.
    let k = running(&mut l, peer(2), 1000, 0);
    assert_eq!(l.event(k, Event::Lost, 5), reply(k.1, Outcome::Unknown));
    let k = running(&mut l, peer(3), 1000, 0);
    assert_eq!(l.event(k, Event::Cancel, 5), Action::Stop);
    assert_eq!(l.event(k, Event::Lost, 6), reply(k.1, Outcome::Unknown));
    // A success before execution, or a Cancelled from the supervisor, is invalid.
    let k = started(&mut l, peer(4), 1000, 0);
    assert_eq!(l.event(k, Event::Finished(ok(1)), 5), Action::Invalid);
    assert_eq!(l.event(k, Event::Finished(Outcome::Cancelled), 5), Action::Invalid);
    assert_eq!(l.event(k, Event::Finished(Outcome::Failed(3, "no".into())), 6), reply(k.1, Outcome::Failed(3, "no".into())));
    // Cancel before the call arrives: Cancelled at once, the call never fetched.
    let p = peer(5);
    let id = l.reserve(p, 0).unwrap();
    assert_eq!(l.event((p, id), Event::Cancel, 1), reply(id, Outcome::Cancelled));
    assert_eq!(l.receive(p, &call(id, 100, 1), 2), reply(id, Outcome::Cancelled));
    println!("stopping: cleanup bound, lost workers, invalid results as expected");
}

/// One timer for the whole ledger, driven at next_due across many calls.
fn timer_order() {
    let mut l = ledger(8);
    let reserved = (peer(1), l.reserve(peer(1), 0).unwrap());
    let b = started(&mut l, peer(2), 100, 0);
    let c = started(&mut l, peer(3), 200, 0);
    let a = started(&mut l, peer(4), 300, 0);
    let d = started(&mut l, peer(5), 500, 0);
    let e = started(&mut l, peer(6), 400, 0);
    assert_eq!(l.event(d, Event::Disconnected, 0), Action::Idle);
    assert_eq!(l.event(e, Event::Disconnected, 0), Action::Idle);
    assert_eq!(l.event(e, Event::Reconnected, 10), Action::Idle);
    let name = |k| [(reserved, "R"), (a, "A"), (b, "B"), (c, "C"), (d, "D"), (e, "E")].iter().find(|x| x.0 == k).unwrap().1;
    let mut seen = vec![];
    let mut last = 0;
    while let Some((t, k)) = l.next_due() {
        assert!(t >= last, "timer went back from {last} to {t}");
        last = t;
        let what = match l.event(k, Event::Poll, t) {
            Action::Stop => "stop",
            Action::Kill(r) if r.outcome == Outcome::Unknown => "kill",
            Action::Idle => "gone",
            other => panic!("{t} {}: {other:?}", name(k)),
        };
        seen.push(format!("{t} {} {what}", name(k)));
        assert!(seen.len() < 40);
    }
    let want = "50 R gone,100 B stop,110 B kill,130 D stop,140 D kill,160 B gone,190 D gone,200 C stop,\
                210 C kill,260 C gone,300 A stop,310 A kill,360 A gone,400 E stop,410 E kill,460 E gone";
    assert_eq!(seen.join(","), want);
    println!("timers: {} steps over six calls in deadline order", seen.len());
}

fn eviction() {
    let mut l = ledger(2);
    let x = running(&mut l, peer(1), 1000, 0);
    let y = l.reserve(peer(2), 10).unwrap();
    assert_eq!(l.reserve(peer(3), 10), None);
    assert_eq!(l.event(x, Event::Finished(ok(5)), 10), reply(x.1, ok(5)));
    // The receipt is kept a full retry window, and holds its place meanwhile.
    assert_eq!(l.reserve(peer(3), 59), None);
    assert_eq!(l.receive(x.0, &call(x.1, 1000, 1), 59), reply(x.1, ok(5)));
    // Then it and the unused reservation go, and their ids answer Unknown.
    let z = l.reserve(peer(3), 60);
    assert!(z.is_some());
    assert!(l.reserve(peer(4), 60).is_some());
    assert_eq!(l.reserve(peer(5), 60), None);
    assert_eq!(l.receive(x.0, &call(x.1, 1000, 1), 60), reply(x.1, Outcome::Unknown));
    assert_eq!(l.receive(peer(2), &call(y, 1000, 1), 60), reply(y, Outcome::Unknown));
    // A running call is never evicted, even long past its deadline unpolled.
    let mut l = ledger(1);
    let r = running(&mut l, peer(1), 100, 0);
    assert_eq!(l.reserve(peer(2), 10_000), None);
    assert_eq!(l.receive(r.0, &call(r.1, 100, 1), 10_000), Action::Attached);
    println!("eviction: receipts kept {RETRY} ms then freed, running calls kept");
}

/// T511's race: simultaneous retries, then results racing cancels.
fn threads() {
    const N: usize = 250;
    let l = Mutex::new(ledger(N));
    let keys: Vec<_> = (0..N).map(|i| (peer(i as u8), l.lock().unwrap().reserve(peer(i as u8), 0).unwrap())).collect();
    let gate = Barrier::new(2 * N);
    let acts: Vec<Action> = scope(|s| {
        let hs: Vec<_> = (0..2 * N).map(|t| {
            let (l, gate, k) = (&l, &gate, keys[t % N]);
            s.spawn(move || { gate.wait(); l.lock().unwrap().receive(k.0, &call(k.1, 1000, 1), 1) })
        }).collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for i in 0..N {
        let (a, b) = (&acts[i], &acts[i + N]);
        assert!(matches!((a, b), (Action::Fetch, Action::Attached) | (Action::Attached, Action::Fetch)), "{i}: {a:?} {b:?}");
    }
    for &k in &keys {
        assert_eq!(l.lock().unwrap().event(k, Event::Ready, 2), Action::Execute);
    }
    let acts: Vec<Action> = scope(|s| {
        let hs: Vec<_> = (0..2 * N).map(|t| {
            let (l, gate, k) = (&l, &gate, keys[t % N]);
            s.spawn(move || {
                gate.wait();
                let e = if t < N { Event::Finished(ok(t as u64)) } else { Event::Cancel };
                l.lock().unwrap().event(k, e, 3)
            })
        }).collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let (mut done, mut cancelled) = (0, 0);
    for (i, &k) in keys.iter().enumerate() {
        let mut l = l.lock().unwrap();
        let want = match (&acts[i], &acts[i + N]) {
            (Action::Reply(r), Action::Idle) if r.outcome == ok(i as u64) => { done += 1; ok(i as u64) }
            (Action::Idle, Action::Stop) => {
                cancelled += 1;
                assert_eq!(l.event(k, Event::Cleaned, 4), reply(k.1, Outcome::Cancelled));
                Outcome::Cancelled
            }
            other => panic!("{i}: {other:?}"),
        };
        assert_eq!(l.receive(k.0, &call(k.1, 1000, 1), 5), reply(k.1, want));
    }
    println!("threads: {} retries, one fetch each; {done} results and {cancelled} cancels kept", 2 * N);
}

fn main() {
    retries_and_changes();
    winners();
    stopping();
    timer_order();
    eviction();
    threads();
    println!("ledger: all as expected");
}
