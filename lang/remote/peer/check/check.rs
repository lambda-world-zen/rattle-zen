// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

// Gaucho Remote peers, in process over socket pairs, with each peer's own folder: calls that fetch,
// build and run, calls served from the cache, and every refusal an honest peer must make.
//   check KIT WORK FIXTURES PROBE            everything but fibers
//   check KIT WORK FIXTURES PROBE fibers     calls as fibers (fibers.rs)
#![allow(dead_code)]
mod bindings;
mod capture;
mod check;
mod identity;
mod linked;
mod lower;
mod optimise;
mod remote;
mod specialise;
mod syntax;

use protocol::{digest, Call, Grant, Hash, Limits, Message, Need, Objects, Outcome, Reply, Ty, Value};
use remote::auth::{self, Keys, Session, HELLO};
use remote::caller::Link;
use remote::peer::{self, Called, Receiver, Served, Times};
use remote::policy::{self, Policy};
use remote::program::{self, Builder, Program, Shape};
use remote::sealed::{self, Stop};
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MS: u64 = 60_000;

fn duo<T: Send, U>(server: impl FnOnce(UnixStream) -> T + Send, client: impl FnOnce(UnixStream) -> U) -> (T, U) {
    let (x, y) = UnixStream::pair().unwrap();
    std::thread::scope(|sc| {
        let h = sc.spawn(move || server(x));
        let u = client(y);
        (h.join().unwrap(), u)
    })
}

/// Serve one connection: what became of the calls that ended on it.
fn receive(r: &Arc<Receiver>, k: &Keys, x: UnixStream) -> Result<Vec<Served>, String> {
    let s = auth::accept(x, k, Limits::default())?;
    let got = Arc::new(Mutex::new(Vec::new()));
    let to = got.clone();
    r.serve(s, Arc::new(move |_: &Call, d: &Served| to.lock().unwrap().push(d.clone())))?;
    let got = got.lock().unwrap().clone();
    Ok(got)
}

fn open<S: Read + Write>(s: S, k: &Keys, to: &Hash) -> Session<S> {
    auth::connect(s, k, to, Limits::default()).unwrap()
}

fn expect_err<T: std::fmt::Debug>(what: &str, r: Result<T, String>, words: &str) -> String {
    match r {
        Err(e) if e.contains(words) => e,
        other => panic!("{what}: expected a refusal with {words:?}, got {other:?}"),
    }
}

fn failed(what: &str, c: Result<Called, String>, words: &str) -> String {
    match c {
        Ok(Called { outcome: Outcome::Failed(peer::REFUSED, e), .. }) if e.contains(words) => e,
        other => panic!("{what}: expected a refused call with {words:?}, got {other:?}"),
    }
}

/// The receiver's half of a reservation, for a receiver played by hand.
fn reserved(s: &mut Session<UnixStream>) {
    assert_eq!(s.recv().unwrap(), Message::Reserve);
    s.send(&Message::Reserved(Some([3; 16]))).unwrap();
}

struct NoReads;
impl sealed::Host for NoReads {
    fn read(&mut self, _: usize, _: u64) -> Result<u16, String> {
        Ok(0)
    }
    fn note(&mut self, _: String) {}
}

/// Flips one bit of the byte at `at` in everything written.
struct Tamper {
    s: UnixStream,
    at: usize,
    n: usize,
}

impl Read for Tamper {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.s.read(b)
    }
}

impl Write for Tamper {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let mut v = b.to_vec();
        if self.at >= self.n && self.at < self.n + v.len() {
            v[self.at - self.n] ^= 1;
        }
        self.s.write_all(&v)?;
        self.n += v.len();
        Ok(v.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.s.flush()
    }
}

fn hello(protocol: u8, me: &Hash, to: &Hash) -> Vec<u8> {
    let mut h = auth::MAGIC.to_vec();
    h.extend_from_slice(&[protocol, 1, 1]);
    h.extend_from_slice(me);
    h.extend_from_slice(to);
    h.extend_from_slice(&[7u8; 32]);
    assert_eq!(h.len(), HELLO);
    h
}

fn text(dir: &Path, f: &str) -> String {
    std::fs::read_to_string(dir.join(f)).unwrap()
}

/// A call that ran and was stopped, or was refused, with these words and no answer.
fn stopped(what: &str, c: Result<Called, String>, code: u16, words: &str) {
    match c {
        Ok(Called { outcome: Outcome::Failed(k, e), .. }) if k == code && e.contains(words) => {}
        other => panic!("{what}: expected failure {code} with {words:?}, got {other:?}"),
    }
}

mod fibers;

fn main() {
    sealed::enter_if_asked();
    let a: Vec<String> = std::env::args().collect();
    let (kit, work, fixtures, probe) = (PathBuf::from(&a[1]), PathBuf::from(&a[2]), PathBuf::from(&a[3]), PathBuf::from(&a[4]));
    let (ha, hb) = (work.join("a"), work.join("b"));
    Keys::init(&ha).unwrap();
    Keys::init(&hb).unwrap();
    Keys::pair(&ha, &hb).unwrap();
    let (ka, kb) = (Keys::load(&ha).unwrap(), Keys::load(&hb).unwrap());
    // peer::call says nothing while it waits, so these receivers bear long silences.
    // With no silence given, the times are the ones the command uses.
    let times = |quiet| if quiet == 0 { Times::default() } else { Times { retry: 60_000, cleanup: 1_500, lease: 1_000, quiet } };
    let fresh = |limits: sealed::Limits, quiet: u64| Receiver::new(hb.join("objects"), Builder::new(&kit, &hb.join("cache")).unwrap(), Policy::new(&hb.join("allow")), limits, times(quiet)).unwrap();
    let rb = fresh(sealed::Limits::default(), 60_000);
    if a.get(5).is_some_and(|m| m == "fibers") {
        return fibers::check(&rb, &ka, &kb, &fixtures, &fresh);
    }
    let twice_src = vec![text(&fixtures, "step.gh"), text(&fixtures, "twice.gh")];
    let twice = program::publish(&twice_src, "twice").unwrap();
    let add = program::publish(&twice_src, "add").unwrap();
    let echo = program::publish(&[text(&fixtures, "echo.gh")], "echo").unwrap();
    assert_eq!(twice.objects.len(), 3);
    assert_eq!(add.signature.input, Ty::Pair(Box::new(Ty::Nat), Box::new(Ty::Nat)));
    assert_eq!(echo.signature.output, Ty::Text);

    // A cold call: the receiver asks for the root, then both sources, builds and runs.
    let (served, called) = duo(|x| receive(&rb, &kb, x), |y| {
        let mut s = open(y, &ka, &kb.me);
        peer::call(&mut s, &twice, vec![], Value::Nat(21), MS)
    });
    let served = served.unwrap();
    assert_eq!(called, Ok(Called { outcome: Outcome::Ok(Ty::Nat, Value::Nat(84)), sent: 3 }));
    assert_eq!((served[0].fetched, served[0].built), (3, true));
    println!("cold: twice 21 = 84, 3 objects sent, built");

    // The same program again, then another entry of the same sources: only its root travels.
    let (served, called) = duo(|x| receive(&rb, &kb, x), |y| {
        let mut s = open(y, &ka, &kb.me);
        let one = peer::call(&mut s, &twice, vec![], Value::Nat(5), MS);
        let two = peer::call(&mut s, &add, vec![], Value::Pair(Box::new(Value::Nat(3)), Box::new(Value::Nat(4))), MS);
        (one, two)
    });
    let served = served.unwrap();
    assert_eq!(called.0, Ok(Called { outcome: Outcome::Ok(Ty::Nat, Value::Nat(20)), sent: 0 }));
    assert_eq!(called.1, Ok(Called { outcome: Outcome::Ok(Ty::Nat, Value::Nat(7)), sent: 1 }));
    assert_eq!(served.iter().map(|d| (d.fetched, d.built)).collect::<Vec<_>>(), vec![(0, false), (1, true)]);
    println!("cached: twice 5 = 20 with nothing sent or built; add 3 4 = 7 with only its root sent");

    let (served, called) = duo(|x| receive(&rb, &kb, x), |y| peer::call(&mut open(y, &ka, &kb.me), &echo, vec![], Value::Text("hola, señor".into()), MS));
    assert_eq!(called, Ok(Called { outcome: Outcome::Ok(Ty::Text, Value::Text("hola, señor".into())), sent: 2 }));
    assert!(served.unwrap()[0].built);
    println!("text: echo \"hola, señor\" comes back unchanged");

    // Peers that are not who they say.
    let stranger = Keys { me: auth::random().unwrap(), peers: vec![(kb.me, auth::random().unwrap())] };
    let (srv, cli) = duo(|x| receive(&rb, &kb, x), |y| auth::connect(y, &stranger, &kb.me, Limits::default()).map(|_| ()));
    expect_err("unknown peer, caller", cli, "unknown peer");
    expect_err("unknown peer, receiver", srv, "unknown peer");
    let impostor = Keys { me: ka.me, peers: vec![(kb.me, auth::random().unwrap())] };
    let (srv, cli) = duo(|x| receive(&rb, &kb, x), |y| auth::connect(y, &impostor, &kb.me, Limits::default()).map(|_| ()));
    expect_err("wrong key, caller", cli, "receiver's proof refused");
    assert!(srv.is_err());
    let (srv, status) = duo(|x| receive(&rb, &kb, x), |mut y| {
        y.write_all(&hello(2, &ka.me, &kb.me)).unwrap();
        let mut answer = [0u8; 65];
        y.read_exact(&mut answer).unwrap();
        y.write_all(&[0u8; 32]).unwrap();
        let mut status = [9u8; 1];
        y.read_exact(&mut status).unwrap();
        status[0]
    });
    assert_eq!(status, auth::PROOF_REFUSED);
    expect_err("forged proof", srv, "proof refused");
    let (srv, answer) = duo(|x| receive(&rb, &kb, x), |mut y| {
        y.write_all(&hello(3, &ka.me, &kb.me)).unwrap();
        let mut answer = [9u8; 4];
        y.read_exact(&mut answer).unwrap();
        answer
    });
    assert_eq!(answer, [auth::OTHER_VERSIONS, 2, 1, 1]);
    expect_err("versions", srv, "version mismatch: protocol 3");
    let (srv, status) = duo(|x| receive(&rb, &kb, x), |mut y| {
        y.write_all(&hello(2, &ka.me, &ka.me)).unwrap();
        let mut status = [9u8; 1];
        y.read_exact(&mut status).unwrap();
        status[0]
    });
    assert_eq!(status, auth::NOT_ME);
    assert!(srv.is_err());
    println!("peers: unknown caller, wrong key, forged proof, other versions and another addressee refused");

    // Frames changed or replayed on the way.
    for at in [HELLO + 32 + 4 + 3, HELLO + 32 + 4 + 8 + 30, HELLO + 32 + 60] {
        let (srv, cli) = duo(|x| receive(&rb, &kb, x), |y| {
            let mut s = open(Tamper { s: y, at, n: 0 }, &ka, &kb.me);
            peer::call(&mut s, &twice, vec![], Value::Nat(1), MS)
        });
        expect_err("altered frame", srv, "not authenticated");
        assert!(cli.is_err());
    }
    let (srv, _) = duo(|x| receive(&rb, &kb, x), |y| {
        let mut s = open(y, &ka, &kb.me);
        s.send(&Message::Hello { max_frame: 1 << 20 }).unwrap();
        s.sent = 0;
        s.send(&Message::Hello { max_frame: 1 << 20 }).unwrap();
        let mut b = [0u8; 1];
        let _ = s.stream.read(&mut b);
    });
    expect_err("replayed frame", srv, "out of order or replayed");
    println!("frames: three altered bytes and one replayed frame end the session");

    // Calls an honest caller never makes.
    let wrong = |f: &dyn Fn(&mut Call)| {
        let mut c = Call { id: auth::random().unwrap(), root: twice.root, signature: twice.signature.signature, remaining_ms: MS, grants: vec![], ty: Ty::Nat, input: Value::Nat(2) };
        f(&mut c);
        duo(|x| receive(&rb, &kb, x), |y| peer::call_with(&mut open(y, &ka, &kb.me), &twice, c)).1
    };
    failed("wrong type", wrong(&|c| { c.ty = Ty::Text; c.input = Value::Text("2".into()); }), "input type");
    failed("wrong signature", wrong(&|c| c.signature = digest(b"Text -> Text")), "signature hash");
    failed("deadline", wrong(&|c| c.remaining_ms = MS + 1), "deadline");
    println!("calls: wrong input type, wrong signature and a deadline over the bound refused");

    // Content changed by the caller: an object that is not its fingerprint, a root that lies.
    let inc = program::publish(&[text(&fixtures, "inc.gh")], "inc").unwrap();
    let (srv, _) = duo(|x| receive(&rb, &kb, x), |y| {
        let mut s = open(y, &ka, &kb.me);
        let c = Call { id: peer::reserve(&mut s).unwrap(), root: inc.root, signature: inc.signature.signature, remaining_ms: MS, grants: vec![], ty: Ty::Nat, input: Value::Nat(1) };
        s.send(&Message::Call(c.clone())).unwrap();
        let Message::Need(n) = s.recv().unwrap() else { panic!("expected a need") };
        let objects = n.hashes.iter().map(|h| (*h, inc.objects.iter().find(|(k, _)| k == h).unwrap().1.clone())).collect();
        let mut frame = Message::Objects(Objects { id: c.id, objects }).encode(&s.limits).unwrap();
        *frame.last_mut().unwrap() ^= 1;
        s.send_frame(&frame).unwrap();
        let mut b = [0u8; 1];
        let _ = s.stream.read(&mut b);
    });
    expect_err("altered object", srv, "does not match its bytes");
    assert!(!hb.join("objects").join(protocol::hex(&inc.root)).exists());
    let lie = program::root_object("add", &program::parse_root(&twice.objects[0].1, 8).unwrap().identity, &[twice.objects[1].0, twice.objects[2].0]);
    let lie_root = digest(&lie);
    let mut objects = twice.objects.clone();
    objects[0] = (lie_root, lie);
    let mut signature = twice.signature.clone();
    signature.root = lie_root;
    let liar = Program { root: lie_root, objects, signature, shape: Shape::default() };
    let said = failed("lying root", duo(|x| receive(&rb, &kb, x), |y| peer::call(&mut open(y, &ka, &kb.me), &liar, vec![], Value::Nat(1), MS)).1, "not the #");
    println!("content: an altered object and a root naming another definition refused ({said})");

    // A receiver that asks for more, or answers what was not asked.
    let rogue = |answer: &(dyn Fn(&Call) -> Message + Sync)| {
        duo(
            |x| {
                let mut s = auth::accept(x, &kb, Limits::default()).unwrap();
                reserved(&mut s);
                let Message::Call(c) = s.recv().unwrap() else { panic!("expected a call") };
                s.send(&answer(&c)).unwrap();
                let mut b = [0u8; 1];
                let _ = s.stream.read(&mut b);
            },
            |y| peer::call(&mut open(y, &ka, &kb.me), &twice, vec![], Value::Nat(1), MS),
        )
        .1
    };
    expect_err("need outside", rogue(&|c| Message::Need(Need { id: c.id, hashes: vec![digest(b"secret")] })), "need outside the call's graph");
    expect_err("result type", rogue(&|c| Message::Reply(Reply { id: c.id, outcome: Outcome::Ok(Ty::Text, Value::Text("84".into())) })), "result type");
    expect_err("other call", rogue(&|_| Message::Reply(Reply { id: [0; 16], outcome: Outcome::Ok(Ty::Nat, Value::Nat(84)) })), "another call");
    println!("receivers: a need outside the graph, a wrong result type and a reply to another call refused");

    // The receiver's own store altered on disk: the cached build is not used.
    let stored = hb.join("objects").join(protocol::hex(&twice.objects[1].0));
    let mut bytes = std::fs::read(&stored).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::remove_file(&stored).unwrap();
    std::fs::write(&stored, bytes).unwrap();
    let (srv, cli) = duo(|x| receive(&rb, &kb, x), |y| peer::call(&mut open(y, &ka, &kb.me), &twice, vec![], Value::Nat(1), MS));
    failed("corrupt store", cli, "corrupt object");
    assert_eq!(srv.unwrap().len(), 1);
    println!("store: an altered stored source refuses the call although its build is cached");
    // Reads. The receiver allows `ka` one object; the call can only narrow that.
    let allow = hb.join("allow");
    let bytes: Vec<u8> = (1..=100).collect();
    let object = policy::allow(&allow, &ka.me, &bytes, 1000, 20_000).unwrap();
    let source = [text(&fixtures, "read.gh")];
    let total = program::publish(&source, "total").unwrap();
    let two = program::publish(&source, "two").unwrap();
    let forever = program::publish(&source, "forever").unwrap();
    assert_eq!((total.shape.reads, two.shape.reads), (1, 2));
    let grant = |object: Hash, max_bytes: u32, ms: u64| Grant { kind: 1, object, max_bytes, ms };
    let ask = |k: &Keys, p: &Program, g: Vec<Grant>, v: Value| {
        let (served, called) = duo(|x| receive(&rb, &kb, x), |y| peer::call(&mut open(y, k, &kb.me), p, g, v, MS));
        let mut served = served.unwrap();
        assert_eq!(served.len(), 1, "no call was served: {called:?}");
        (served.remove(0), called)
    };
    let nat = |n: u64| Ok(Called { outcome: Outcome::Ok(Ty::Nat, Value::Nat(n)), sent: 0 });
    let (served, called) = ask(&ka, &total, vec![grant(object, 1000, MS)], Value::Nat(0));
    assert_eq!((called.map(|c| c.outcome), served.built), (Ok(Outcome::Ok(Ty::Nat, Value::Nat(5050))), true));
    assert_eq!(ask(&ka, &total, vec![grant(object, 100, MS)], Value::Nat(0)).1, nat(5050));
    assert_eq!(ask(&ka, &total, vec![grant(object, 1, MS)], Value::Nat(99)).1, nat(100));
    let other = policy::allow(&allow, &ka.me, b"other", 1000, 20_000).unwrap();
    let pair = Value::Pair(Box::new(Value::Nat(1000)), Box::new(Value::Nat(1)));
    let said = ask(&ka, &two, vec![grant(object, 9, MS), grant(other, 9, MS)], pair).1.unwrap().outcome;
    assert_eq!(said, Outcome::Ok(Ty::Nat, Value::Nat(2116)));
    println!("reads: 100 granted bytes add up to 5050, exactly 100 are enough, and two grants go to their own arguments");

    // Refused before anything is fetched, or at the read that breaks the grant. The build is cached.
    let refused = |what: &str, k: &Keys, p: &Program, g: Vec<Grant>, words: &str| {
        let zero = || Box::new(Value::Nat(0));
        let (served, called) = ask(k, p, g, if p.shape.reads == 2 { Value::Pair(zero(), zero()) } else { Value::Nat(0) });
        failed(what, called, words);
        served
    };
    let secret = digest(b"secret");
    assert_eq!(refused("not allowed", &ka, &total, vec![grant(secret, 9, MS)], "does not allow that object").fetched, 0);
    refused("no grant", &ka, &total, vec![], "reads 1 objects and the call grants 0");
    refused("a grant too many", &ka, &inc, vec![grant(object, 9, MS)], "reads 0 objects and the call grants 1");
    refused("no bytes", &ka, &total, vec![grant(object, 0, MS)], "for no bytes");
    refused("twice", &ka, &two, vec![grant(object, 9, MS), grant(object, 9, MS)], "granted twice");
    let hc = work.join("c");
    Keys::init(&hc).unwrap();
    Keys::pair(&hc, &hb).unwrap();
    let kc = Keys::load(&hc).unwrap();
    let kb2 = Keys::load(&hb).unwrap();
    let called = duo(|x| receive(&rb, &kb2, x), |y| peer::call(&mut open(y, &kc, &kb.me), &total, vec![grant(object, 9, MS)], Value::Nat(0), MS)).1;
    failed("another peer's object", called, "does not allow that object");
    let over = |what: &str, g: Grant, words: &str| stopped(what, ask(&ka, &total, vec![g], Value::Nat(0)).1, peer::RUN_FAILED, words);
    over("caller's bytes", grant(object, 99, MS), "read refused: more bytes than granted");
    let small = policy::allow(&allow, &ka.me, b"small", 4, 20_000).unwrap();
    over("receiver's bytes", grant(small, 1000, MS), "read refused: more bytes than granted");
    println!("grants: an object not allowed, another peer's, none, one too many, twice, for no bytes, and one byte past either side's limit refused");

    // Time and revocation, on a program that would read for ever.
    let long = |what: &str, g: Grant, code: u16, words: &str| {
        let t = Instant::now();
        stopped(what, ask(&ka, &forever, vec![g], Value::Nat(0)).1, code, words);
        t.elapsed().as_millis()
    };
    let many = policy::allow(&allow, &ka.me, b"many", 1 << 30, 20_000).unwrap();
    long("build", grant(many, 9, MS), peer::RUN_FAILED, "more bytes than granted");
    let caller = long("caller's time", grant(many, 1 << 30, 700), peer::RUN_FAILED, "the grant has expired");
    let brief = policy::allow(&allow, &ka.me, b"brief", 1 << 30, 300).unwrap();
    let receiver = long("receiver's time", grant(brief, 1 << 30, MS), peer::RUN_FAILED, "the grant has expired");
    long("expired before it ran", grant(many, 9, 0), peer::REFUSED, "the grant has expired");
    let taken = std::thread::scope(|sc| {
        sc.spawn(|| {
            std::thread::sleep(Duration::from_millis(500));
            policy::revoke(&allow, &ka.me, &many).unwrap();
        });
        long("taken back while running", grant(many, 1 << 30, MS), peer::RUN_FAILED, "the grant was taken back")
    });
    // The grants' clock counts whole milliseconds, rounded down: a grant may end one early, never late.
    assert!((699..5000).contains(&caller) && (299..5000).contains(&receiver) && (500..5000).contains(&taken), "{caller} {receiver} {taken}");
    policy::revoke(&allow, &ka.me, &object).unwrap();
    let served = refused("taken back, build cached", &ka, &total, vec![grant(object, 1000, MS)], "does not allow that object");
    assert!(!served.built);
    println!("time: a reading program stopped after {caller} ms (caller's 700), {receiver} ms (receiver's 300) and {taken} ms (taken back at 500); then refused with its build cached");

    // A program can't take more than its arguments hand it.
    let twin = "remoteRead0 : Nat -> Nat\nremoteRead0 n = 7\n\nmine : (Nat -> Nat) -> Nat -> Nat\nmine read n = remoteRead0 n\n".to_string();
    assert!(program::publish(&[twin], "mine").is_err(), "a program naming the receiver's own read");
    let print = "say : Nat ->{Console} Nat\nsay n = n\n".to_string();
    expect_err("another ability", program::publish(&[print], "say").map(|_| ()), "has only the reads it is handed");
    println!("abilities: an entry that prints, or defines the receiver's own read, refused");

    // Limits, on Gaucho programs and on ones that never could come from Gaucho.
    let tight = fresh(sealed::Limits { cpu_ms: 400, memory_mib: 64, output: 1000 }, 60_000);
    let greedy = [text(&fixtures, "greedy.gh")];
    let use_up = |entry: &str, v: Value, words: &str| {
        let p = program::publish(&greedy, entry).unwrap();
        stopped(entry, duo(|x| receive(&tight, &kb, x), |y| peer::call(&mut open(y, &ka, &kb.me), &p, vec![], v, MS)).1, peer::RUN_FAILED, words);
    };
    use_up("fib", Value::Nat(60), "stopped at its processor limit");
    use_up("hoard", Value::Nat(50_000_000), "stopped at its memory limit");
    use_up("grow", Value::Pair(Box::new(Value::Text("x".into())), Box::new(Value::Nat(10))), "stopped at its output limit");
    let fib = program::publish(&greedy, "fib").unwrap();
    let t = Instant::now();
    let late = duo(|x| receive(&rb, &kb, x), |y| peer::call(&mut open(y, &ka, &kb.me), &fib, vec![], Value::Nat(60), 600)).1;
    assert_eq!(late, Ok(Called { outcome: Outcome::Cancelled, sent: 0 }), "deadline");
    assert!(t.elapsed() < Duration::from_secs(5));
    assert_eq!(duo(|x| receive(&tight, &kb, x), |y| peer::call(&mut open(y, &ka, &kb.me), &fib, vec![], Value::Nat(20), MS)).1, nat(6765));
    let raw = |mode: &str, words: &str| {
        let r = sealed::run(&probe, &[mode], &[], false, Instant::now() + Duration::from_millis(1500), tight.limits, &Stop::default(), &mut NoReads);
        expect_err(mode, r, words);
    };
    raw("eat", "stopped at its memory limit");
    raw("spin", "stopped at its processor limit");
    raw("stubborn", "stopped at its processor limit");
    raw("threads", "stopped at its processor limit");
    raw("sleep", "stopped at its deadline");
    raw("flood", "not an answer");
    raw("crash", "the program stopped");
    println!("limits: processor, memory, output and deadline each stop a program, and the next call answers 6765");

    // A build is closed off as well: this backend tries to leave.
    let fake = work.join("fake");
    std::fs::create_dir_all(&fake).unwrap();
    std::fs::create_dir_all(work.join("stage")).unwrap();
    std::fs::create_dir_all(work.join("library")).unwrap();
    std::fs::write(work.join("sentinel"), "secret").unwrap();
    let script = format!("#!/bin/bash\n[[ -z ${{GAUCHO_MARKER:-}} ]] && echo no-marker\ncat {0}/sentinel\necho x > {0}/escaped\necho x > inside && echo wrote-inside\n(echo x > /dev/tcp/127.0.0.1/$1) && echo connected\nexit 1\n", work.display());
    std::fs::write(fake.join("rattle-mac"), script).unwrap();
    std::fs::set_permissions(fake.join("rattle-mac"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    std::env::set_var("GAUCHO_MARKER", "1");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let plain = std::process::Command::new("bash").arg("-c").arg(format!("cd {}; {} {port} 2>&1; rm -f escaped inside", work.display(), fake.join("rattle-mac").display())).output().unwrap();
    let plain = String::from_utf8_lossy(&plain.stdout).into_owned();
    assert!(plain.contains("secret") && plain.contains("connected") && !plain.contains("no-marker"), "plain: {plain}");
    let script = std::fs::read_to_string(fake.join("rattle-mac")).unwrap().replace("#!/bin/bash\n", "#!/bin/bash\nexec 1>&2\n");
    std::fs::write(fake.join("rattle-mac"), script).unwrap();
    let said = sealed::build(&work.join("stage"), &work.join("library"), &fake, &fake.join("rattle-mac"), &[&port], Instant::now() + Duration::from_secs(10), &Stop::default()).unwrap_err();
    assert!(said.contains("no-marker") && said.contains("wrote-inside") && !said.contains("secret") && !said.contains("connected") && !work.join("escaped").exists(), "sealed: {said}");
    println!("builds: a backend that tries can't read a user's file, write outside, connect or see the environment, and can in the open");
    println!("peer: all as expected");
}
