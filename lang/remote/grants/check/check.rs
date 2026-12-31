//! The grant table against the proved model's rules, then under threads.
use grants::{Grants, Handle, Refused, Refused::*};
use protocol::{digest, Call, Grant, Hash, Ty, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Barrier};
use std::thread::{scope, yield_now};

const A: Hash = [1; 32];
const B: Hash = [2; 32];

fn call(n: u8, ms: u64, grants: &[(Hash, u32, u64)]) -> Call {
    let grants = grants.iter().map(|&(object, max_bytes, ms)| Grant { kind: 1, object, max_bytes, ms }).collect();
    Call { id: [n; 16], root: [0; 32], signature: [0; 32], remaining_ms: ms, grants, ty: Ty::Unit, input: Value::Unit }
}
fn data(tag: u8, n: usize) -> Arc<[u8]> {
    (0..n).map(|i| tag ^ (i * 7 + i / 251) as u8).collect()
}

/// specs/Lib.antt of deploy/rattle/grant-proof, line for line. `until` there
/// is the last moment a right holds, here the first it does not.
mod model {
    #[derive(Clone)]
    pub struct Right { pub reads: Vec<usize>, pub bytes: u64, pub until: u64 }
    pub fn covers(r: &Right, o: usize, n: u64, t: u64) -> bool { r.reads.contains(&o) && n <= r.bytes && t <= r.until }
    pub fn meet(a: &Right, b: &Right) -> Right {
        Right { reads: a.reads.iter().copied().filter(|o| b.reads.contains(o)).collect(),
                bytes: a.bytes.min(b.bytes), until: a.until.min(b.until) }
    }
    pub enum Handle { Live(u8, Right), Revoked }
    pub fn allows(h: &Handle, by: u8, o: usize, n: u64, t: u64) -> bool {
        match h { Handle::Live(c, r) => *c == by && covers(r, o, n, t), Handle::Revoked => false }
    }
}

fn rules() {
    let time = AtomicU64::new(1000);
    let g = Grants::new(|| time.load(SeqCst), 3, 4096);
    let x = data(1, 5000);
    let y = data(2, 100);
    let (hx, hy) = (digest(&x), digest(&y));
    assert_eq!(g.allow(A, x.clone(), 4096, 10_000), hx);
    g.allow(A, y.clone(), 1 << 40, u64::MAX);

    // remote.md's example: 30 s offered, 10 s and 4 KiB permitted.
    g.admit(A, &call(1, 60_000, &[(hx, 1 << 20, 30_000), (hy, 60, 5)])).unwrap();
    time.store(1002, SeqCst);
    let h = g.issue((A, [1; 16])).unwrap();
    assert_eq!((h[0].max_bytes, h[0].until, h[0].size, h[0].object), (4096, 11_002, 5000, hx));
    assert_eq!((h[1].max_bytes, h[1].until), (60, 1005));
    let k = (A, [1; 16]);
    assert_eq!(g.read(k, h[0].id, 900, 4000).unwrap(), &x[900..4900]);
    assert_eq!(g.read(k, h[0].id, 0, 97), Err(OverLimit));
    assert_eq!(g.read(k, h[0].id, 4999, 2), Err(OutOfRange));
    assert_eq!(g.read(k, h[0].id, u64::MAX, 2), Err(OutOfRange));
    assert_eq!(g.read(k, h[0].id, 0, 4097), Err(TooLong));
    // None of the four refusals cost anything: exactly 96 are left.
    assert_eq!(g.read(k, h[0].id, 4904, 96).unwrap(), &x[4904..]);
    assert_eq!(g.read(k, h[0].id, 0, 1), Err(OverLimit));

    // Another call, another peer with the same call ID, an invented handle.
    g.admit(A, &call(2, 60_000, &[])).unwrap();
    assert!(g.issue((A, [2; 16])).unwrap().is_empty());
    for (key, id) in [((A, [2; 16]), h[1].id), ((B, [1; 16]), h[1].id), (k, 999)] {
        assert_eq!(g.read(key, id, 0, 1), Err(NoHandle));
    }
    assert_eq!(g.read(k, h[1].id, 0, 1).unwrap(), &y[..1]);
    time.store(1005, SeqCst);
    assert_eq!(g.read(k, h[1].id, 0, 1), Err(Expired));
    time.store(1003, SeqCst);
    assert_eq!(g.read(k, h[1].id, 0, 1), Err(Expired), "a clock that steps back");

    // Refused whole, with nothing left open.
    let before = g.open();
    let bad: [(Hash, &[(Hash, u32, u64)], Refused); 5] = [
        (B, &[(hx, 1, 9)], NotAllowed), (A, &[(hx, 1, 9), ([9; 32], 1, 9)], NotAllowed),
        (A, &[(hx, 1, 9), (hx, 1, 9)], BadGrant), (A, &[(hx, 0, 9)], BadGrant), (A, &[(hx, 1, 0)], Expired)];
    for (peer, grants, why) in bad {
        let got = g.admit(peer, &call(3, 100, grants)).and_then(|_| g.issue((peer, [3; 16])).map(|_| ()));
        assert_eq!(got, Err(why));
        assert_eq!(g.open(), before);
    }
    assert_eq!(g.admit(A, &call(1, 9, &[])), Err(Again));
    assert_eq!(g.issue(k), Err(Again));
    g.admit(A, &call(3, 100, &[(hy, 9, 9)])).unwrap();
    assert_eq!(g.admit(A, &call(4, 9, &[])), Err(Busy));
    // Stopped before it started; then a permission withdrawn while compiling.
    g.close((A, [3; 16]));
    assert_eq!(g.issue((A, [3; 16])), Err(Closed));
    g.admit(A, &call(3, 100, &[(hy, 9, 9)])).unwrap();
    g.revoke(A, hy);
    assert_eq!(g.issue((A, [3; 16])), Err(NotAllowed));
    // A new rule for the same object doesn't revive old handles.
    g.allow(A, y.clone(), 50, 50);
    g.admit(A, &call(3, 100, &[(hy, 9, 9)])).unwrap();
    let old = g.issue((A, [3; 16])).unwrap()[0].id;
    assert!(g.read((A, [3; 16]), old, 0, 1).is_ok());
    g.allow(A, y.clone(), 50, 50);
    assert_eq!(g.read((A, [3; 16]), old, 0, 1), Err(NoHandle));
    for n in 1..4 { g.close((A, [n; 16])); }
    assert_eq!(g.open(), (0, 0));
    println!("rules: as written, 4 costless refusals, 5 calls refused whole");
}

/// Random runs: every answer equal to the model's.
fn against_model() {
    let mut seed = 0x9E3779B97F4A7C15u64;
    let mut r = |n: u64| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed % n };
    let objects: Vec<_> = (0..3).map(|i| data(i, 64)).collect();
    let hashes: Vec<Hash> = objects.iter().map(|o| digest(o)).collect();
    let (mut yes, mut no, mut issued) = (0u64, 0u64, 0u64);
    for _ in 0..40_000 {
        let time = AtomicU64::new(100);
        let g = Grants::new(|| time.load(SeqCst), 4, 64);
        // The policy for one object at a time: a rule and a grant each make one Right.
        let policy: Vec<Option<(u64, u64)>> = (0..3).map(|_| (r(4) > 0).then(|| (r(40), r(12)))).collect();
        for (o, p) in policy.iter().enumerate() {
            if let Some((b, ms)) = p { g.allow(A, objects[o].clone(), *b, *ms); }
        }
        let mut held: Vec<(Handle, usize, model::Handle, u64)> = vec![];
        for c in 1..3u8 {
            let (o, b, ms, whole) = (r(3) as usize, 1 + r(40), r(12), 1 + r(12));
            let start = time.load(SeqCst);
            let admitted = g.admit(A, &call(c, whole, &[(hashes[o], b as u32, ms)]));
            assert_eq!(admitted.is_ok(), policy[o].is_some());
            time.fetch_add(r(4), SeqCst);
            let now = time.load(SeqCst);
            let got = g.issue((A, [c; 16]));
            let Some((pb, pms)) = policy[o] else { assert_eq!(got, Err(Closed)); continue };
            let (cu, pu) = (start + ms.min(whole), now + pms);
            if cu == 0 || pu == 0 { continue }
            let right = model::meet(&model::Right { reads: vec![o], bytes: b, until: cu - 1 },
                                    &model::Right { reads: vec![o], bytes: pb, until: pu - 1 });
            assert_eq!(got.is_ok(), now <= right.until);
            if let Ok(h) = got { issued += 1; let left = right.bytes; held.push((h[0], o, model::Handle::Live(c, right), left)); }
        }
        for _ in 0..12 {
            if held.is_empty() { break }
            match r(12) {
                0 => { let o = r(3) as usize; g.revoke(A, hashes[o]);
                       for h in &mut held { if h.1 == o { h.2 = model::Handle::Revoked } } }
                1 => { let c = 1 + r(2) as u8; g.close((A, [c; 16]));
                       for h in &mut held { if matches!(&h.2, model::Handle::Live(k, _) if *k == c) { h.2 = model::Handle::Revoked } } }
                2 | 3 => { time.fetch_add(r(4), SeqCst); }
                _ => {
                    let i = r(held.len() as u64) as usize;
                    let (h, o, m, left) = &mut held[i];
                    let (by, n) = (1 + r(2) as u8, r(20));
                    let ok = model::allows(m, by, *o, n, time.load(SeqCst)) && n <= *left;
                    let got = g.read((A, [by; 16]), h.id, 3, n as usize);
                    assert_eq!(got.is_ok(), ok, "model says {ok}, table {got:?}");
                    if ok { assert_eq!(got.unwrap(), &objects[*o][3..3 + n as usize]); *left -= n; yes += 1 } else { no += 1 }
                }
            }
        }
    }
    assert!(yes > 10_000 && no > 10_000 && issued > 10_000);
    println!("model: {} reads in 40000 runs answered the same, {yes} served and {no} refused", yes + no);
}

/// Eight workers' threads on one handle, never a byte past its limit or lost.
fn one_limit() {
    let object = data(5, 4096);
    for round in 0..300u64 {
        let g = Grants::new(|| 0, 1, 64);
        let limit = 2000 + round;
        let h = g.allow(A, object.clone(), limit, 10);
        g.admit(A, &call(1, 10, &[(h, u32::MAX, 10)])).unwrap();
        let id = g.issue((A, [1; 16])).unwrap()[0].id;
        let (total, gate) = (AtomicU64::new(0), Barrier::new(8));
        scope(|s| for t in 0..8u64 {
            let (g, object, total, gate) = (&g, &object, &total, &gate);
            s.spawn(move || {
                gate.wait();
                for (i, n) in (0..).zip([7usize, 1].iter().cycle()) {
                    let at = ((t * 501 + i) % 4000) as usize;
                    match g.read((A, [1; 16]), id, at as u64, *n) {
                        Ok(b) => { assert_eq!(b, &object[at..at + n]); total.fetch_add(*n as u64, SeqCst); }
                        Err(e) => { assert_eq!(e, OverLimit); if *n == 1 { break } }
                    }
                }
            });
        });
        assert_eq!(total.load(SeqCst), limit);
    }
    println!("limit: 300 rounds of 8 threads on one handle, exactly the limit each time");
}

/// Nothing is served by a read that starts after revoke, close or the
/// deadline; the other call's handle keeps working through it.
fn taken_back() {
    let (x, y) = (data(6, 4096), data(7, 4096));
    let (mut served, mut stopped) = (0u64, 0u64);
    for round in 0..600 {
        let time = AtomicU64::new(0);
        let g = Grants::new(|| time.load(SeqCst), 2, 4096);
        let (hx, hy) = (g.allow(A, x.clone(), u64::MAX, 100), g.allow(A, y.clone(), u64::MAX, u64::MAX));
        g.admit(A, &call(1, 1000, &[(hx, u32::MAX, 1000)])).unwrap();
        g.admit(A, &call(2, 1000, &[(hy, u32::MAX, 1000)])).unwrap();
        let (a, b) = (g.issue((A, [1; 16])).unwrap()[0].id, g.issue((A, [2; 16])).unwrap()[0].id);
        let (over, seen, gate) = (AtomicBool::new(false), AtomicU64::new(0), Barrier::new(5));
        let refused = AtomicU64::new(0);
        scope(|s| {
            for _ in 0..4 {
                let (g, over, seen, gate, refused) = (&g, &over, &seen, &gate, &refused);
                s.spawn(move || { gate.wait(); loop {
                    let late = over.load(SeqCst);
                    match g.read((A, [1; 16]), a, 0, 4096) {
                        Ok(_) => { assert!(!late, "served after it was taken back"); seen.fetch_add(1, SeqCst); }
                        Err(e) => { assert_eq!(e, if round % 3 == 2 { Expired } else { NoHandle }); refused.fetch_add(1, SeqCst); break }
                    }
                }});
            }
            gate.wait();
            while seen.load(SeqCst) < 5 { yield_now() }
            match round % 3 { 0 => g.revoke(A, hx), 1 => g.close((A, [1; 16])), _ => time.store(100, SeqCst) }
            over.store(true, SeqCst);
            assert_eq!(g.read((A, [2; 16]), b, 0, 10).unwrap(), &y[..10]);
        });
        served += seen.load(SeqCst);
        stopped += refused.load(SeqCst);
    }
    assert_eq!(stopped, 2400);
    println!("taken back: {served} reads before, 0 after, over 600 races of revoke, close and deadline");
}

fn main() {
    rules();
    against_model();
    one_limit();
    taken_back();
    println!("all as expected");
}
