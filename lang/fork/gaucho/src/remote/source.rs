// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! A Gaucho program that calls another Mac from its own source. The program defines the remote entry
//! under the entry's own name, with the entry's parameters and an `Io (Option T)` where the entry gives
//! `T` (or `Io T`): that definition is what runs when the program runs alone. Run through
//! `gaucho-remote run`, the definition is replaced by the call to the peer, so the program itself starts,
//! joins, races, times out and cancels the remote fiber with ioStart, ioJoin, ioRace, ioTimeout and
//! ioCancel. An answer arrives as Some; a call the peer refused, cancelled on its side or lost on the way
//! gives None, and why goes to standard error. Cancelling the local fiber cancels the remote one, and the
//! local fiber ends only once the peer has said the call is over, so its clean-ups have run there first.
//!
//! The built program talks to `gaucho-remote run` over two pipes: it writes calls and cancellations on
//! descriptor 3 and reads answers on descriptor 4. Numbers are big-endian, texts carry their length.
//!   call    'c' ID(8) INPUT        cancel  'k' ID(8)
//!   answer  'a' ID(8) 1 NAT  or  'a' ID(8) 2 TEXT      no answer  'a' ID(8) 0

use crate::check::{self, Target, View};
use crate::lower;
use super::program::{self, io_of, params, wire, LIBRARY};
use super::caller::{Fiber, Link};
use super::program::{Builder, Program, FLAGS};
use super::{peer, sealed};
use protocol::{digest, hex, Outcome, Signature, Ty, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The program's files as the checker reads them: the standard library, then the program.
pub fn files(text: &str) -> Vec<(String, String, bool)> {
    let mut f: Vec<(String, String, bool)> = LIBRARY.iter().map(|(n, t)| (n.to_string(), t.to_string(), true)).collect();
    f.push(("main.gh".into(), text.to_string(), false));
    f
}

fn option_of(v: &View) -> Option<&View> {
    match v {
        View::App(f, a) if matches!(&**f, View::Con(n) if n == "Option") => Some(&**a),
        _ => None,
    }
}

/// The local definition must take the entry's parameters and give `Io (Option T)`.
fn stands_for(entry: &str, v: &View, sig: &Signature) -> Result<(), String> {
    let want = format!("{} -> Io (Option {})", params(&sig.input).iter().map(program::render).collect::<Vec<_>>().join(" -> "), program::render(&sig.output));
    let wrong = || format!("{entry} here must be {want}, the type of the remote {entry} with its answer optional");
    let mut ps = Vec::new();
    let mut t = v;
    while let View::Fun(a, b, labels) = t {
        if !labels.is_empty() {
            return Err(wrong());
        }
        ps.push(wire(a).map_err(|_| wrong())?);
        t = b;
    }
    let out = io_of(t).and_then(option_of).ok_or_else(wrong)?;
    if ps != params(&sig.input) || wire(out).map_err(|_| wrong())? != sig.output {
        return Err(wrong());
    }
    Ok(())
}

fn rust(t: &Ty) -> &'static str {
    if *t == Ty::Text { "String" } else { "usize" }
}

/// The program lowered by this peer's compiler, with `entry` calling the peer.
pub fn client(text: &str, entry: &str, sig: &Signature) -> Result<String, String> {
    let files = files(text);
    let mut c = check::check_sources(&files).map_err(program::refused)?;
    let scheme = c.scheme_view(entry).map_err(|_| format!("the program defines no {entry} to stand for the remote one"))?;
    stands_for(entry, &scheme.ty, sig)?;
    let (_, graph) = lower::prepare(&files)?;
    let at = graph.iter().position(|f| matches!(&f.target, Target::Def(n) if n == entry));
    let Some(at) = at else {
        return Err(format!("main never reaches {entry}, so nothing would call the peer"));
    };
    let mut out = lower::compile(&files)?;
    let local = format!("fn g{at}(");
    if out.matches(&local).count() != 1 {
        return Err(format!("the lowered program has {} of {local:?}", out.matches(&local).count()));
    }
    out = out.replacen(&local, &format!("fn remote_local_g{at}("), 1);
    out.push_str(LINE);
    let ps = params(&sig.input);
    let args: Vec<String> = ps.iter().enumerate().map(|(i, p)| format!("x{i}: {}", rust(p))).collect();
    let frame: String = ps
        .iter()
        .enumerate()
        .map(|(i, p)| if *p == Ty::Text { format!("remote_put_text(&mut m, &x{i}); ") } else { format!("m.extend_from_slice(&(x{i} as u64).to_be_bytes()); ") })
        .collect();
    let (ty, decode) = match sig.output {
        Ty::Text => ("String", "remote_get_text(&b)"),
        _ => ("usize", "remote_get_nat(&b)"),
    };
    out.push_str(&format!(
        "fn g{at}({}) -> D_Io<D_Option<{ty}>> {{\n    let mut m = Vec::new(); {frame}\n    remote_call(m, |b: Vec<u8>| -> {ty} {{ {decode} }})\n}}\n",
        args.join(", ")
    ));
    Ok(out)
}

/// Build the program with this peer's kit, or take it from HOME's cache.
pub fn build(builder: &Builder, code: &str) -> Result<PathBuf, String> {
    let key = digest(&[&digest(code.as_bytes())[..], &builder.compiler[..], FLAGS.as_bytes()].concat());
    let app = builder.cache.join(format!("client-{}", hex(&key))).join("app");
    if app.is_file() {
        return Ok(app);
    }
    let stage = builder.cache.join(format!(".client-{}-{}", std::process::id(), hex(&key)));
    std::fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let result = (|| {
        std::fs::write(stage.join("main.rt"), code).map_err(|e| e.to_string())?;
        let library = builder.cache.join("library");
        std::fs::create_dir_all(&library).map_err(|e| e.to_string())?;
        let deadline = Instant::now() + Duration::from_secs(600);
        sealed::build(&stage, &library, &builder.kit, &builder.kit.join("rattle-mac"), &[FLAGS, "--app", "main.rt", "-o", "app"], deadline, &sealed::Stop::default())?;
        std::fs::create_dir_all(app.parent().unwrap()).map_err(|e| e.to_string())?;
        match std::fs::rename(stage.join("app"), &app) {
            Ok(()) => Ok(()),
            Err(_) if app.is_file() => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    })();
    let _ = std::fs::remove_dir_all(&stage);
    result.map(|_| app)
}

extern "C" {
    fn dup2(from: i32, to: i32) -> i32;
    fn fcntl(fd: i32, command: i32, ...) -> i32;
}

fn say(a: &Mutex<std::io::PipeWriter>, id: u64, v: Option<&Value>) {
    let mut m = vec![b'a'];
    m.extend_from_slice(&id.to_be_bytes());
    match v {
        Some(Value::Nat(n)) => {
            m.push(1);
            m.extend_from_slice(&n.to_be_bytes());
        }
        Some(Value::Text(t)) => {
            m.push(2);
            m.extend_from_slice(&(t.len() as u64).to_be_bytes());
            m.extend_from_slice(t.as_bytes());
        }
        _ => m.push(0),
    }
    let mut a = a.lock().unwrap();
    let _ = a.write_all(&m).and_then(|_| a.flush());
}

/// Run the built program with no environment, answering its calls over `link`. Its exit code.
pub fn run(app: &Path, entry: &str, link: Link<TcpStream>, program: Arc<Program>, within: u64) -> Result<i32, String> {
    let (mut calls, calls_w) = std::io::pipe().map_err(|e| e.to_string())?;
    let (answers_r, answers) = std::io::pipe().map_err(|e| e.to_string())?;
    let (w, r) = (calls_w.as_raw_fd(), answers_r.as_raw_fd());
    let mut c = std::process::Command::new(app);
    c.env_clear();
    unsafe {
        c.pre_exec(move || {
            for (from, to) in [(w, 3), (r, 4)] {
                if from == to {
                    fcntl(to, 2, 0);
                } else if dup2(from, to) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let mut child = c.spawn().map_err(|e| format!("{}: {e}", app.display()))?;
    drop((calls_w, answers_r));
    let answers = Arc::new(Mutex::new(answers));
    let open: Arc<Mutex<HashMap<u64, Arc<Fiber<TcpStream>>>>> = Arc::default();
    let ps = params(&program.signature.input);
    let mut take = |n: usize| -> Option<Vec<u8>> {
        let mut b = vec![0u8; n];
        calls.read_exact(&mut b).ok().map(|_| b)
    };
    let nat = |b: &[u8]| b.iter().fold(0u64, |n, x| n * 256 + *x as u64);
    while let Some(head) = take(9) {
        let id = nat(&head[1..9]);
        match head[0] {
            b'k' => {
                let f = open.lock().unwrap().get(&id).cloned();
                if let Some(f) = f {
                    f.cancel();
                }
            }
            b'c' => {
                let mut words = Vec::new();
                for p in &ps {
                    let Some(n) = take(8) else { break };
                    let n = nat(&n);
                    words.push(if *p == Ty::Text {
                        String::from_utf8_lossy(&take(n as usize).unwrap_or_default()).into_owned()
                    } else {
                        n.to_string()
                    });
                }
                let started = peer::input(&program.signature.input, &words).and_then(|input| link.start(program.clone(), vec![], input, within));
                match started {
                    Err(e) => {
                        eprintln!("{entry}: {e}");
                        say(&answers, id, None);
                    }
                    Ok(f) => {
                        let f = Arc::new(f);
                        open.lock().unwrap().insert(id, f.clone());
                        let (open, answers, entry) = (open.clone(), answers.clone(), entry.to_string());
                        std::thread::spawn(move || {
                            match f.join().map(|c| c.outcome) {
                                Ok(Outcome::Ok(_, v)) => say(&answers, id, Some(&v)),
                                Ok(o) => {
                                    eprintln!("{entry}: {o:?}");
                                    say(&answers, id, None);
                                }
                                Err(e) => {
                                    eprintln!("{entry}: {e}");
                                    say(&answers, id, None);
                                }
                            }
                            open.lock().unwrap().remove(&id);
                        });
                    }
                }
            }
            _ => return Err("the program wrote something that is not a call".into()),
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    // Calls the program left running are cancelled with it.
    let left: Vec<_> = open.lock().unwrap().drain().map(|(_, f)| f).collect();
    drop(left);
    Ok(status.code().unwrap_or(1))
}

/// The built program's side of the pipes.
const LINE: &str = r#"
fn remote_put_text(m: &mut Vec<u8>, t: &String) { m.extend_from_slice(&(t.len() as u64).to_be_bytes()); m.extend_from_slice(t.as_bytes()); }
fn remote_get_nat(b: &[u8]) -> usize { let mut n = 0usize; for x in &b[..8] { n = n * 256 + *x as usize; } n }
fn remote_get_text(b: &[u8]) -> String { String::from_utf8_lossy(&b[8..]).into_owned() }
type RemoteWait = Box<dyn FnOnce(Option<Vec<u8>>) + Send>;
struct RemoteLine { out: Mutex<std::fs::File>, next: Mutex<u64>, waiting: Mutex<Vec<(u64, RemoteWait)>> }
static REMOTE_LINE: std::sync::OnceLock<Arc<RemoteLine>> = std::sync::OnceLock::new();
fn remote_line() -> Arc<RemoteLine> {
    REMOTE_LINE.get_or_init(|| {
        let out = match std::fs::OpenOptions::new().write(true).open("/dev/fd/3") { Ok(f) => f, Err(_) => { eprintln!("this program calls another Mac: run it with gaucho-remote run"); std::process::exit(70) } };
        let line = Arc::new(RemoteLine { out: Mutex::new(out), next: Mutex::new(0), waiting: Mutex::new(Vec::new()) });
        let l = line.clone();
        std::thread::spawn(move || l.listen());
        line
    }).clone()
}
impl RemoteLine {
    fn send(&self, m: &[u8]) { use std::io::Write; let mut o = self.out.lock().unwrap(); if o.write_all(m).is_err() || o.flush().is_err() { std::process::exit(70) } }
    fn answer(&self, id: u64, v: Option<Vec<u8>>) {
        let found = { let mut w = self.waiting.lock().unwrap(); match w.iter().position(|(i, _)| *i == id) { Some(at) => Some(w.remove(at).1), None => None } };
        if let Some(k) = found { k(v); }
    }
    fn listen(&self) {
        use std::io::Read;
        let mut input = match std::fs::File::open("/dev/fd/4") { Ok(f) => f, Err(_) => std::process::exit(70) };
        let mut take = |n: usize| -> Vec<u8> { let mut b = vec![0u8; n]; if input.read_exact(&mut b).is_err() { std::process::exit(70) } b };
        loop {
            let head = take(10);
            let mut id = 0u64; for x in &head[1..9] { id = id * 256 + *x as u64; }
            if head[9] == 0 { self.answer(id, None); continue; }
            let n = take(8);
            let len = remote_get_nat(&n);
            let mut b = n.clone();
            if head[9] == 2 { b.extend(take(len)); }
            self.answer(id, Some(b));
        }
    }
}
// One call to the peer each time the Io runs. While it waits the fiber is parked; cancelling it asks the
// peer to stop and waits for the peer's last word, so the fiber ends after the remote clean-ups.
fn remote_call<A: Clone + Send + Sync + 'static>(m: Vec<u8>, decode: fn(Vec<u8>) -> A) -> D_Io<D_Option<A>> {
    D_Io(Arc::new(move || {
        let out: Slot<D_Option<A>> = slot(None);
        let o = out.clone();
        let m = m.clone();
        (Io::WithRt(Box::new(move |rt| {
            let rt = rt.clone();
            let done = Cell::new();
            let (waiting, released) = (done.clone(), done.clone());
            let line = remote_line();
            let id = { let mut n = line.next.lock().unwrap(); *n += 1; *n };
            bracket(move || {
                let l = line.clone();
                l.waiting.lock().unwrap().push((id, Box::new(move |v: Option<Vec<u8>>| {
                    *o.lock().unwrap() = Some(match v { Some(b) => D_Option::Some(decode(b)), None => D_Option::None });
                    done.complete(&rt, Outcome::Ok(0));
                })));
                let mut c = vec![b'c']; c.extend_from_slice(&id.to_be_bytes()); c.extend_from_slice(&m);
                l.send(&c);
                0
            }, move |_| Io::Await(waiting, Box::new(|_| pure(0))),
            move |_| {
                let l = remote_line();
                let open = l.waiting.lock().unwrap().iter().any(|(i, _)| *i == id);
                if open { let mut c = vec![b'k']; c.extend_from_slice(&id.to_be_bytes()); l.send(&c); }
                Io::Await(released, Box::new(|_| pure(0)))
            })
        })), out)
    }))
}
"#;
