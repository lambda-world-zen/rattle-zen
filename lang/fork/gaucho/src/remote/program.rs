// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! What travels and what the receiver makes of it. A remote program is a root object naming its entry,
//! the entry's canonical identity and its source objects by fingerprint (SHA-256 of the bytes); a call
//! names the root by its fingerprint. The receiver trusts none of it: it fetches only what the root
//! lists, verifies every digest, checks the sources with its own compiler, recomputes the entry's
//! identity, refuses the program unless it is the one the root claims, and derives the entry's signature
//! itself. It then lowers the program with its own compiler, builds it with its own kit, caches the
//! build by root, compiler and flags, and passes each call's input at run time.
//!
//! An entry that reads takes its reads first, one function `Nat -> Nat` for each grant of the call, in
//! order: the byte at an offset, or 256 past the end. That argument is the program's only way to a
//! granted object; it can't name one. It is a pure function: the object can't change, and a read the
//! receiver refuses ends the program instead of answering.
//!
//! An entry whose result is an `Io` runs as a fiber of this receiver. A request to stop reaches it as a
//! cancellation: its clean-ups (ioGuarantee) run, innermost first, and so do those of every fiber it
//! started and left behind, before the call is over. After its reads such an entry may take one
//! `Text -> Io Unit`, which writes a line to the receiver's log.

use crate::check::{self, Target, View};
use crate::identity;
use crate::lower;
use super::sealed::{self, Answer, Host, Limits, Stop};
use protocol::{digest, hex, Hash, Signature, Ty, Value};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub const SOURCE: &[u8] = b"gaucho-remote-source v1\n";
pub const ROOT: &[u8] = b"gaucho-remote-root v1\n";
pub const FLAGS: &str = "-O3";

/// A program as its sender publishes it: the root and every object it reaches, root first.
pub struct Program {
    pub root: Hash,
    pub objects: Vec<(Hash, Vec<u8>)>,
    pub signature: Signature,
    pub shape: Shape,
}

/// What an entry's type says beside its input and result.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shape {
    /// How many grants a call must bring.
    pub reads: usize,
    /// It takes the receiver's log.
    pub note: bool,
    /// Its result is an Io.
    pub fiber: bool,
}

/// What this peer's compiler says of an entry.
pub struct Checked {
    pub identity: String,
    pub shape: Shape,
    pub input: Ty,
    pub output: Ty,
}

/// A root object, parsed.
pub struct Root {
    pub entry: String,
    pub identity: String,
    pub sources: Vec<Hash>,
}

pub fn source_object(text: &str) -> Vec<u8> {
    let mut b = SOURCE.to_vec();
    b.extend_from_slice(text.as_bytes());
    b
}

pub fn source_text(object: &[u8]) -> Result<String, String> {
    let body = object.strip_prefix(SOURCE).ok_or("not a Gaucho Remote source object")?;
    String::from_utf8(body.to_vec()).map_err(|_| "source object is not UTF-8".to_string())
}

pub fn root_object(entry: &str, identity: &str, sources: &[Hash]) -> Vec<u8> {
    let mut t = format!("entry {entry}\nidentity {identity}\n");
    for s in sources {
        t.push_str(&format!("source {}\n", hex(s)));
    }
    let mut b = ROOT.to_vec();
    b.extend_from_slice(t.as_bytes());
    b
}

fn is_name(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some('a'..='z')) && c.all(|c| c.is_ascii_alphanumeric() || c == '_') && s != "main"
}

pub fn parse_root(object: &[u8], max_sources: usize) -> Result<Root, String> {
    let body = object.strip_prefix(ROOT).ok_or("not a Gaucho Remote root object")?;
    let text = std::str::from_utf8(body).map_err(|_| "root object is not UTF-8")?;
    let mut lines = text.lines();
    let entry = lines.next().and_then(|l| l.strip_prefix("entry ")).filter(|e| is_name(e)).ok_or("root object: no entry")?;
    let identity = lines
        .next()
        .and_then(|l| l.strip_prefix("identity "))
        .filter(|i| i.len() == 64 && i.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
        .ok_or("root object: no identity")?;
    let mut sources = Vec::new();
    for l in lines {
        let h = l.strip_prefix("source ").and_then(super::auth::unhex).ok_or("root object: malformed source line")?;
        if sources.contains(&h) {
            return Err("root object: a source listed twice".into());
        }
        sources.push(h);
    }
    if sources.is_empty() || sources.len() > max_sources {
        return Err("root object: no sources, or more than this receiver takes".into());
    }
    if root_object(entry, identity, &sources) != object {
        return Err("root object is not in canonical form".into());
    }
    Ok(Root { entry: entry.into(), identity: identity.into(), sources })
}

/// The type of a value the receiver can pass in and read back from a built program.
pub fn wire(v: &View) -> Result<Ty, String> {
    match v {
        View::Con(n) if n == "Nat" => Ok(Ty::Nat),
        View::Con(n) if n == "Text" => Ok(Ty::Text),
        _ => Err("only Nat and Text parameters and results are callable remotely yet".into()),
    }
}

pub fn render(t: &Ty) -> String {
    match t {
        Ty::Unit => "Unit".into(),
        Ty::Bool => "Bool".into(),
        Ty::Nat => "Nat".into(),
        Ty::Text => "Text".into(),
        Ty::Pair(a, b) => format!("({}, {})", render(a), render(b)),
        Ty::Option(a) => format!("Option ({})", render(a)),
        Ty::List(a) => format!("List ({})", render(a)),
    }
}

/// The signature hash: what a caller and a receiver must agree the entry's type is.
pub fn signature_hash(s: Shape, input: &Ty, output: &Ty) -> Hash {
    let note = if s.note { "(Text -> Io Unit) -> " } else { "" };
    let io = if s.fiber { "Io " } else { "" };
    digest(format!("gaucho-remote-signature v1\n{}{note}{} -> {io}{}\n", "(Nat -> Nat) -> ".repeat(s.reads), render(input), render(output)).as_bytes())
}

pub fn params(input: &Ty) -> Vec<Ty> {
    match input {
        Ty::Pair(a, b) => vec![(**a).clone(), (**b).clone()],
        t => vec![t.clone()],
    }
}

fn placeholder(t: &Ty) -> &'static str {
    if *t == Ty::Text { "\"\"" } else { "0" }
}

/// The standard library is this peer's own and never travels. What an entry uses of it is part of the
/// entry's identity, so peers whose libraries differ there refuse each other's program.
pub const LIBRARY: [(&str, &str); 4] = [
    ("prelude.rz", include_str!("../library/prelude.rz")),
    ("concurrent.rz", include_str!("../library/concurrent.rz")),
    ("integers.gh", include_str!("../library/integers.gh")),
    ("text.gh", include_str!("../library/text.gh")),
];

/// Keep the prelude and concurrency definitions. As in the CLI, a source
/// supplying its own integer or text declarations takes precedence.
fn files(texts: &[String], main: String) -> Vec<(String, String, bool)> {
    let program = texts.join("\n");
    let mut f = Vec::new();
    for (name, source) in LIBRARY {
        if name.ends_with(".rz") || check::library_wanted(source, &program) {
            f.push((name.to_string(), source.to_string(), true));
        }
    }
    f.extend(texts.iter().enumerate().map(|(i, t)| (format!("source{i}.gh"), t.clone(), false)));
    f.push(("main.gh".into(), main, false));
    f
}

/// A main that reaches the entry, with a stand-in for each read that `lowered` replaces.
fn call_main(entry: &str, s: Shape, input: &Ty, output: &Ty) -> String {
    let mut m = String::new();
    let mut args = Vec::new();
    for i in 0..s.reads {
        m.push_str(&format!("remoteRead{i} : Nat -> Nat\nremoteRead{i} at = 0\n\n"));
        args.push(format!("remoteRead{i}"));
    }
    if s.note {
        args.push("remoteNote".into());
    }
    args.extend(params(input).iter().map(|t| placeholder(t).to_string()));
    let main = "main : Unit ->{Console} Unit\nmain = print";
    if !s.fiber {
        return m + &format!("{main} ({entry} {})\n", args.join(" "));
    }
    let note = if s.note { "remoteNote : Text -> Io Unit\nremoteNote t = ioPure ()\n\n" } else { "" };
    m + &format!("{note}remoteEnd : Option {} -> Text\nremoteEnd r = \"\"\n\n{main} (remoteEnd (ioRun ({entry} {})))\n", render(output), args.join(" "))
}

pub fn io_of(v: &View) -> Option<&View> {
    match v {
        View::App(f, a) if matches!(&**f, View::Con(n) if n == "Io") => Some(&**a),
        _ => None,
    }
}

fn is_note(v: &View) -> bool {
    let con = |v: &View, name: &str| matches!(v, View::Con(n) if n == name);
    matches!(v, View::Fun(a, b, l) if con(a, "Text") && io_of(b).is_some_and(|u| con(u, "Unit")) && l.is_empty())
}

fn is_read(v: &View) -> bool {
    let nat = |v: &View| matches!(v, View::Con(n) if n == "Nat");
    matches!(v, View::Fun(a, b, l) if nat(a) && nat(b) && l.is_empty())
}

pub fn refused(r: (check::Refused, Vec<String>)) -> String {
    format!("{} {}", check::place(r.0.loc, &r.1), r.0.message)
}

/// Check the sources with this peer's compiler: the entry's identity and its wire signature.
pub fn verify(entry: &str, texts: &[String]) -> Result<Checked, String> {
    if !is_name(entry) {
        return Err(format!("{entry} cannot be a remote entry"));
    }
    let mut c = check::check_sources(&files(texts, "main : Unit ->{Console} Unit\nmain = print 0\n".into())).map_err(refused)?;
    let scheme = c.scheme_view(entry)?;
    if !scheme.given.is_empty() {
        return Err(format!("{entry} needs class evidence; a remote entry must be monomorphic"));
    }
    let mut ps = Vec::new();
    let mut shape = Shape::default();
    let mut t = scheme.ty;
    while let View::Fun(a, b, labels) = t {
        if ps.is_empty() && !shape.note && is_read(&a) {
            shape.reads += 1;
        } else if ps.is_empty() && !shape.note && is_note(&a) {
            shape.note = true;
        } else {
            ps.push(wire(&a)?);
        }
        if !labels.is_empty() {
            return Err(format!("{entry} uses abilities ({}); a remote entry has only the reads it is handed", labels.join(", ")));
        }
        t = *b;
    }
    let output = match io_of(&t) {
        Some(a) => {
            shape.fiber = true;
            wire(a)?
        }
        None if shape.note => return Err(format!("{entry} takes the receiver's log but is not an Io")),
        None => wire(&t)?,
    };
    let input = match ps.len() {
        1 => ps.pop().unwrap(),
        2 => {
            let b = ps.pop().unwrap();
            Ty::Pair(Box::new(ps.pop().unwrap()), Box::new(b))
        }
        _ => return Err(format!("{entry} must take one or two parameters")),
    };
    let mut c = check::check_sources(&files(texts, call_main(entry, shape, &input, &output))).map_err(refused)?;
    let identity = identity::identify_one(&mut c, entry)?.id;
    Ok(Checked { identity, shape, input, output })
}

/// Publish sources (each a file's text) with one entry: objects, root and signature.
pub fn publish(texts: &[String], entry: &str) -> Result<Program, String> {
    let Checked { identity, shape, input, output } = verify(entry, texts)?;
    let mut objects: Vec<(Hash, Vec<u8>)> = Vec::new();
    let mut sources = Vec::new();
    for t in texts {
        let b = source_object(t);
        let h = digest(&b);
        if !sources.contains(&h) {
            sources.push(h);
            objects.push((h, b));
        }
    }
    let r = root_object(entry, &identity, &sources);
    let root = digest(&r);
    objects.insert(0, (root, r));
    Ok(Program { root, objects, shape, signature: Signature { root, signature: signature_hash(shape, &input, &output), input, output } })
}

/// The worker's side of its two pipes: big-endian numbers, texts with their length. After the input a
/// thread of its own listens, so a request to stop, or the receiver's end, is noticed at any time.
const CHANNEL: &str = r#"
fn remote_try(n: usize) -> Option<Vec<u8>> { use std::io::Read; let mut b = vec![0u8; n]; if std::io::stdin().read_exact(&mut b).is_err() { None } else { Some(b) } }
fn remote_take(n: usize) -> Vec<u8> { match remote_try(n) { Some(b) => b, None => std::process::exit(70) } }
fn remote_nat() -> usize { let mut n = 0usize; for x in remote_take(8) { n = n * 256 + x as usize; } n }
fn remote_text() -> String { let n = remote_nat(); match String::from_utf8(remote_take(n)) { Ok(t) => t, Err(_) => std::process::exit(70) } }
struct RemoteHost { out: std::sync::Mutex<()>, turn: std::sync::Mutex<()>, got: std::sync::Mutex<Option<usize>>, came: std::sync::Condvar, stopped: std::sync::atomic::AtomicBool, root: RemoteRoot }
impl RemoteHost {
    fn new() -> std::sync::Arc<RemoteHost> { std::sync::Arc::new(RemoteHost { out: std::sync::Mutex::new(()), turn: std::sync::Mutex::new(()), got: std::sync::Mutex::new(None), came: std::sync::Condvar::new(), stopped: std::sync::atomic::AtomicBool::new(false), root: RemoteRoot::new() }) }
    fn put(&self, b: &[u8]) -> bool { use std::io::Write; let _one = self.out.lock().unwrap(); let mut o = std::io::stdout(); o.write_all(b).is_ok() && o.flush().is_ok() }
    fn answer(&self, b: &[u8]) { if !self.put(b) { std::process::exit(70) } }
    fn is_stopped(&self) -> bool { self.stopped.load(std::sync::atomic::Ordering::SeqCst) }
    fn stop(&self) { self.stopped.store(true, std::sync::atomic::Ordering::SeqCst); self.root.stop(); }
    fn deliver(&self, v: usize) { *self.got.lock().unwrap() = Some(v); self.came.notify_all(); }
    // Once stopping, a read says the object ends here: the program's answer no longer counts.
    fn read(&self, grant: usize, at: usize) -> usize {
        let _one = self.turn.lock().unwrap();
        if self.is_stopped() { return 256usize; }
        let mut m = vec![b'r', grant as u8]; m.extend_from_slice(&(at as u64).to_be_bytes()); self.answer(&m);
        let mut g = self.got.lock().unwrap();
        loop { if let Some(v) = g.take() { return v; } g = self.came.wait(g).unwrap(); }
    }
    fn listen(&self) {
        loop {
            let Some(t) = remote_try(1) else { break };
            if t[0] == b's' { self.stop(); }
            else if t[0] == b'x' { self.stop(); self.deliver(256usize); }
            else { let Some(b) = remote_try(2) else { break }; self.deliver(b[0] as usize * 256 + b[1] as usize); }
        }
        self.stop();
        self.deliver(256usize);
        std::thread::sleep(std::time::Duration::from_secs(2));
        std::process::exit(70);
    }
}
"#;

/// A program that isn't an Io holds nothing: it just ends.
const PLAIN: &str = r#"
struct RemoteRoot;
impl RemoteRoot { fn new() -> RemoteRoot { RemoteRoot } fn stop(&self) { std::process::exit(70) } }
"#;

/// An Io runs under one root fiber. Stopping cancels it, and the root's own release then cancels every
/// fiber the program started with ioStart and waits for their clean-ups.
const FIBER: &str = r#"
struct RemoteRoot(Mutex<Option<(Arc<Rt>, Fiber)>>);
impl RemoteRoot {
    fn new() -> RemoteRoot { RemoteRoot(Mutex::new(None)) }
    fn stop(&self) { if let Some((rt, f)) = &*self.0.lock().unwrap() { rt.cancel(f); } }
}
static REMOTE_STARTED: Mutex<Vec<Fiber>> = Mutex::new(Vec::new());
fn remote_drain() -> Io {
    delay(|| {
        let left = std::mem::take(&mut *REMOTE_STARTED.lock().unwrap());
        if left.is_empty() { pure(0) } else { bind(cancel_all_and_wait(Arc::new(Mutex::new(left))), |_| remote_drain()) }
    })
}
fn remote_note(host: Arc<RemoteHost>, t: String) -> D_Io<()> {
    D_Io(Arc::new(move || {
        let (host, t) = (host.clone(), t.clone());
        (delay(move || { let mut m = vec![b'l']; m.extend_from_slice(&(t.len() as u64).to_be_bytes()); m.extend_from_slice(t.as_bytes()); host.put(&m); pure(0) }), slot(Some(())))
    }))
}
fn remote_run<A: Clone + Send + Sync + 'static>(host: Arc<RemoteHost>, x: D_Io<A>) -> Option<A> {
    let (work, out) = (x.0)();
    let r = run(8, move |rt| {
        let rt = rt.clone();
        fork(bracket(|| 0, move |_| work, |_| remote_drain()), move |f| {
            *host.root.0.lock().unwrap() = Some((rt, f.clone()));
            if host.is_stopped() { host.stop(); }
            join(&f, |o| pure(match o { Outcome::Ok(_) => 1, Outcome::Canceled => 0 }))
        })
    });
    match r.outcome { Outcome::Ok(1) => take(&out), _ => None }
}
"#;

/// The program lowered by this peer's compiler, with a main that talks to the receiver.
pub fn lowered(entry: &str, texts: &[String], shape: Shape, input: &Ty, output: &Ty) -> Result<String, String> {
    let files = files(texts, call_main(entry, shape, input, output));
    let (_, graph) = lower::prepare(&files)?;
    let index = |name: &str| graph.iter().position(|f| matches!(&f.target, Target::Def(n) if n == name));
    let entry = index(entry).ok_or("the entry is not reachable")?;
    let mut out = lower::compile(&files)?;
    // Exactly one of each, or this lowering isn't the one these replacements were written for.
    let mut swap = |from: &str, to: &str| match out.matches(from).count() {
        1 => {
            out = out.replacen(from, to, 1);
            Ok(())
        }
        n => Err(format!("the lowered program has {n} of {from:?}")),
    };
    swap(&format!("fn g{entry}("), &format!("fn g{entry}("))?;
    swap("fn main() {", "fn remote_unused_main() {")?;
    if shape.fiber {
        let start = "move |h| put(&o, D_Fiber(h, sx))";
        swap(start, "move |h| { REMOTE_STARTED.lock().unwrap().push(h.clone()); put(&o, D_Fiber(h, sx)) }")?;
    }
    out.push_str(CHANNEL);
    out.push_str(if shape.fiber { FIBER } else { PLAIN });
    out.push_str("fn main() {\n");
    for (i, p) in params(input).iter().enumerate() {
        out.push_str(&format!("    let x{i} = {}();\n", if *p == Ty::Text { "remote_text" } else { "remote_nat" }));
    }
    out.push_str("    let host = RemoteHost::new();\n    let h = host.clone();\n    std::thread::spawn(move || h.listen());\n");
    let mut args = Vec::new();
    for i in 0..shape.reads {
        out.push_str(&format!("    let h = host.clone();\n    let read{i} = std::sync::Arc::new(move |at: usize| -> usize {{ h.read({i}usize, at) }});\n"));
        args.push(format!("read{i}"));
    }
    if shape.note {
        out.push_str("    let h = host.clone();\n    let note = Arc::new(move |t: String| -> D_Io<()> { remote_note(h.clone(), t) });\n");
        args.push("note".into());
    }
    // A program lowered to the shared value form (one that uses type classes, as the standard library
    // does) takes and gives shared values and runs its steps to the end.
    let shared = out.lines().any(|line| line.starts_with("fn jump(i: usize"));
    if shared && (shape.fiber || shape.reads > 0 || shape.note) {
        return Err("not lowered yet: a remote function with grants or fibers in a program that uses type classes".into());
    }
    let wrap = |i: usize, p: &Ty| if !shared { format!("x{i}") } else if *p == Ty::Text { format!("V::T(x{i})") } else { format!("V::N(x{i})") };
    args.extend(params(input).iter().enumerate().map(|(i, p)| wrap(i, p)));
    let call = if shared {
        format!("run(g{entry}({})).{}()", args.join(", "), if *output == Ty::Text { "text" } else { "nat" })
    } else {
        format!("g{entry}({})", args.join(", "))
    };
    if shape.fiber {
        out.push_str(&format!("    let r = match remote_run(host.clone(), {call}) {{ Some(r) => r, None => {{ host.answer(b\"c\"); return; }} }};\n"));
    } else {
        out.push_str(&format!("    let r = {call};\n"));
    }
    out.push_str(match output {
        Ty::Text => "    let mut m = vec![b't']; m.extend_from_slice(&(r.len() as u64).to_be_bytes()); m.extend_from_slice(r.as_bytes());\n",
        _ => "    let mut m = vec![b'n']; m.extend_from_slice(&(r as u64).to_be_bytes());\n",
    });
    out.push_str("    host.answer(&m);\n}\n");
    Ok(out)
}

/// Where the receiver builds: its kit's backend and the fingerprint of the whole compiler.
pub struct Builder {
    pub kit: PathBuf,
    pub cache: PathBuf,
    pub compiler: Hash,
}

impl Builder {
    /// The compiler is this executable (the checker, identity and lowering passes) and the kit's backend.
    pub fn new(kit: &Path, cache: &Path) -> Result<Builder, String> {
        let me = std::fs::read(std::env::current_exe().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let backend = std::fs::read(kit.join("rattle-mac")).map_err(|e| format!("no backend in the kit: {e}"))?;
        let compiler = digest(&[digest(&me), digest(&backend)].concat());
        // The backend runs from its own folder, where a relative path would mean another place.
        let whole = |p: &Path| std::path::absolute(p).map_err(|e| format!("{}: {e}", p.display()));
        Ok(Builder { kit: whole(kit)?, cache: whole(cache)?, compiler })
    }

    pub fn key(&self, root: &Hash) -> Hash {
        digest(&[&root[..], &self.compiler[..], FLAGS.as_bytes()].concat())
    }

    /// The built program for `root`, from the cache or built now (true when built now).
    pub fn build(&self, root: &Hash, entry: &str, texts: &[String], shape: Shape, sig: &Signature, deadline: Instant, stop: &Stop) -> Result<(PathBuf, bool), String> {
        let dir = self.cache.join(hex(&self.key(root)));
        let app = dir.join("app");
        if app.is_file() {
            return Ok((app, false));
        }
        let code = lowered(entry, texts, shape, &sig.input, &sig.output)?;
        let stage = self.cache.join(format!(".build-{}-{}", std::process::id(), hex(&super::auth::random::<8>()?)));
        std::fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
        let result = (|| {
            std::fs::write(stage.join("main.rt"), &code).map_err(|e| e.to_string())?;
            let library = self.cache.join("library");
            std::fs::create_dir_all(&library).map_err(|e| e.to_string())?;
            sealed::build(&stage, &library, &self.kit, &self.kit.join("rattle-mac"), &[FLAGS, "--app", "main.rt", "-o", "app"], deadline, stop)?;
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            match std::fs::rename(stage.join("app"), &app) {
                Ok(()) => Ok(()),
                Err(_) if app.is_file() => Ok(()),
                Err(e) => Err(e.to_string()),
            }
        })();
        let _ = std::fs::remove_dir_all(&stage);
        result.map(|_| (app, true))
    }
}

fn frame(v: &Value) -> Result<Vec<u8>, String> {
    match v {
        Value::Nat(n) => Ok(n.to_be_bytes().to_vec()),
        Value::Text(t) => Ok([&(t.len() as u64).to_be_bytes()[..], t.as_bytes()].concat()),
        Value::Pair(a, b) => Ok([frame(a)?, frame(b)?].concat()),
        _ => Err("an input the built program cannot take".into()),
    }
}

/// Run a built program once on one input, sealed, with the call's reads and within its limits. None: it
/// was stopped, and cleaned up.
#[allow(clippy::too_many_arguments)]
pub fn run(app: &Path, input: &Value, output: &Ty, fiber: bool, deadline: Instant, limits: Limits, stop: &Stop, host: &mut dyn Host) -> Result<Option<Value>, String> {
    match (sealed::run(app, &[], &frame(input)?, fiber, deadline, limits, stop, host)?, output) {
        (Answer::Stopped, _) => Ok(None),
        (Answer::Nat(n), Ty::Nat) => Ok(Some(Value::Nat(n))),
        (Answer::Text(t), Ty::Text) => String::from_utf8(t).map(|t| Some(Value::Text(t))).map_err(|_| "the answer is not UTF-8".into()),
        _ => Err("an answer of another type".into()),
    }
}
