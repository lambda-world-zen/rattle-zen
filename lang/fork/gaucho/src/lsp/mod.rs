// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! gaucho lsp: a language server over stdio. Every open .gh file is checked against the library on each
//! change, with the modules it imports as the editor holds them or as they are on the disk, and its refusal
//! published as a diagnostic at its exact place (a hole's report included); a change to a module checks the
//! open documents that import it again. At a
//! hole, completion and code actions offer the fills the search module finds by cost, each already
//! rechecked by Gaucho in place. Searches run on worker threads over a snapshot of the document; an edit,
//! close or cancel answers the request at once as changed and stops its search, and a late result is
//! dropped. A code action carries no edit, only the command gaucho.fill with the version it was offered
//! for: when it is chosen the server refuses it if the document has changed since or the hole is gone, and
//! otherwise sends the editor a versioned edit (workspace/applyEdit). So a stale fill never applies, even
//! in an editor that skips version checks.

pub mod diagnostic;
pub mod edit;
pub mod requests;
pub mod wire;

use edit::{position, quote, Change, Position};
use requests::{Body, Coordinator, Id, Reply};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

// ---------------------------------------------------------------- a small JSON value
// ---------------------------------------------------------------- a small JSON value
#[derive(Clone, Debug, PartialEq)]
enum J {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

impl J {
    fn get(&self, k: &str) -> Option<&J> {
        match self {
            J::Obj(v) => v.iter().find(|(n, _)| n == k).map(|(_, x)| x),
            _ => None,
        }
    }
    fn path(&self, ks: &[&str]) -> Option<&J> {
        ks.iter().try_fold(self, |j, k| j.get(k))
    }
    fn str(&self) -> Option<&str> {
        if let J::Str(s) = self { Some(s) } else { None }
    }
    fn int(&self) -> Option<i64> {
        if let J::Num(s) = self { s.parse().ok() } else { None }
    }
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
    depth: usize,
}

fn parse(text: &str) -> Option<J> {
    let mut p = P { s: text.as_bytes(), i: 0, depth: 0 };
    let v = p.value()?;
    p.ws();
    (p.i == p.s.len()).then_some(v)
}

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn lit(&mut self, w: &str, v: J) -> Option<J> {
        self.s[self.i..].starts_with(w.as_bytes()).then(|| {
            self.i += w.len();
            v
        })
    }
    fn value(&mut self) -> Option<J> {
        self.ws();
        self.depth += 1;
        if self.depth > 64 {
            return None;
        }
        let v = match *self.s.get(self.i)? {
            b'n' => self.lit("null", J::Null),
            b't' => self.lit("true", J::Bool(true)),
            b'f' => self.lit("false", J::Bool(false)),
            b'"' => self.string().map(J::Str),
            b'[' => {
                self.i += 1;
                let mut v = Vec::new();
                if !self.eat(b']') {
                    loop {
                        v.push(self.value()?);
                        if self.eat(b']') { break; }
                        if !self.eat(b',') { return None; }
                    }
                }
                Some(J::Arr(v))
            }
            b'{' => {
                self.i += 1;
                let mut v = Vec::new();
                if !self.eat(b'}') {
                    loop {
                        self.ws();
                        let k = self.string()?;
                        if !self.eat(b':') { return None; }
                        v.push((k, self.value()?));
                        if self.eat(b'}') { break; }
                        if !self.eat(b',') { return None; }
                    }
                }
                Some(J::Obj(v))
            }
            b'-' | b'0'..=b'9' => {
                let st = self.i;
                self.i += 1;
                while self.i < self.s.len() && matches!(self.s[self.i], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
                    self.i += 1;
                }
                Some(J::Num(String::from_utf8(self.s[st..self.i].to_vec()).ok()?))
            }
            _ => None,
        };
        self.depth -= 1;
        v
    }
    fn hex4(&mut self) -> Option<u32> {
        let h = std::str::from_utf8(self.s.get(self.i..self.i + 4)?).ok()?;
        self.i += 4;
        u32::from_str_radix(h, 16).ok()
    }
    fn string(&mut self) -> Option<String> {
        if self.s.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut out = String::new();
        loop {
            let st = self.i;
            while self.i < self.s.len() && self.s[self.i] != b'"' && self.s[self.i] != b'\\' {
                if self.s[self.i] < 0x20 { return None; }
                self.i += 1;
            }
            out.push_str(std::str::from_utf8(&self.s[st..self.i]).ok()?);
            match *self.s.get(self.i)? {
                b'"' => {
                    self.i += 1;
                    return Some(out);
                }
                _ => {
                    self.i += 1;
                    let c = *self.s.get(self.i)?;
                    self.i += 1;
                    out.push(match c {
                        b'"' => '"', b'\\' => '\\', b'/' => '/', b'b' => '\u{8}', b'f' => '\u{c}',
                        b'n' => '\n', b'r' => '\r', b't' => '\t',
                        b'u' => {
                            let a = self.hex4()?;
                            let code = if (0xD800..0xDC00).contains(&a) {
                                if self.s.get(self.i..self.i + 2)? != b"\\u" { return None; }
                                self.i += 2;
                                let b = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&b) { return None; }
                                0x10000 + ((a - 0xD800) << 10) + (b - 0xDC00)
                            } else {
                                a
                            };
                            char::from_u32(code)?
                        }
                        _ => return None,
                    });
                }
            }
        }
    }
}

// ---------------------------------------------------------------- replies
fn id_json(id: &Id) -> String {
    match id {
        Id::Num(n) => n.to_string(),
        Id::Str(s) => quote(s),
    }
}

fn result(id: &Id, r: &str) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":{},"result":{r}}}"#, id_json(id))
}

fn error(id: &Id, code: i32, msg: &str) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":{},"error":{{"code":{code},"message":{}}}}}"#, id_json(id), quote(msg))
}

fn reply(r: Reply<Result<String, String>>) -> String {
    match r.body {
        Body::Ok(Ok(items)) => result(&r.id, &items),
        Body::Ok(Err(why)) => error(&r.id, -32603, &why),
        Body::Err(code, why) => error(&r.id, code, why),
    }
}

fn pos(j: &J) -> Option<Position> {
    Some(Position {
        line: j.get("line")?.int()?.try_into().ok()?,
        character: j.get("character")?.int()?.try_into().ok()?,
    })
}

fn range_json(a: Position, b: Position) -> String {
    format!(r#"{{"start":{{"line":{},"character":{}}},"end":{{"line":{},"character":{}}}}}"#, a.line, a.character, b.line, b.character)
}

// ---------------------------------------------------------------- checking
/// The path a file: URI names, its %XX bytes decoded; any other URI as it is.
fn path_of(uri: &str) -> String {
    let Some(rest) = uri.strip_prefix("file://") else { return uri.to_string() };
    let b = rest.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16);
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| rest.to_string())
}

/// What one document is checked with: the library files it needs, the modules it imports, itself.
struct Sources {
    files: Vec<(String, String, bool)>,
    /// The document among `files`.
    user: usize,
    /// The program's folder, ending in /; the files of the program are named from there.
    root: String,
    /// A mistake in reading the modules, such as one that does not exist.
    refused: Option<crate::syntax::Refusal>,
}

/// The sources of the document at `uri`. A module is read as the editor holds it when it is open there, and
/// from the disk otherwise. A document that is only a module (an export list and no main) belongs to a program
/// whose folder may be further up: the nearest one that finds what it imports. It is checked with an empty main.
fn sources(libs: &[(String, String)], open: &HashMap<String, String>, uri: &str, text: &str) -> Sources {
    use crate::syntax::modules;
    let path = path_of(uri);
    let disk = uri.starts_with("file://");
    let read = |p: &str| match open.get(p) {
        Some(t) => Ok(t.clone()),
        None if disk => std::fs::read_to_string(p).map_err(|e| e.to_string()),
        None => Err(String::from("not open")),
    };
    let only_module = modules::only_module(text);
    let mut best: Option<(String, Vec<(String, String)>, Option<crate::syntax::Refusal>)> = None;
    let mut root = path.rfind('/').map_or(String::new(), |i| path[..i + 1].to_string());
    loop {
        let name = &path[root.len()..];
        let (own, refused) = match modules::load_from("", name, text.to_string(), 0, |p| read(&format!("{root}{p}"))) {
            Ok(own) => (own, None),
            Err((r, own)) => (own, Some(r)),
        };
        let found = refused.is_none();
        if best.as_ref().map_or(true, |b| found || own.len() > b.1.len()) {
            best = Some((root.clone(), own, refused));
        }
        // One folder up, never past the first.
        let up = root.trim_end_matches('/').rfind('/').map(|i| root[..i + 1].to_string());
        match up {
            Some(up) if only_module && !found && up.len() < root.len() => root = up,
            _ => break,
        }
    }
    let (root, own, mut refused) = best.unwrap_or_default();
    let mut files: Vec<(String, String, bool)> = crate::resolve::library_for(libs, &own).into_iter().map(|(n, t)| (n, t, true)).collect();
    // The document is read first; when all went well it stands after what it imports.
    let user = files.len() + if refused.is_some() { 0 } else { own.len() - 1 };
    if let Some(r) = refused.as_mut() {
        r.at.file += files.len() as u16;
    }
    files.extend(own.into_iter().map(|(n, t)| (n, t, false)));
    if only_module && refused.is_none() {
        files.push((String::from("main.gh"), String::from("main : Unit -> Unit\nmain = ()\n"), false));
    }
    Sources { files, user, root, refused }
}

/// The diagnostics notification for one version of a document: the checker's refusal at its place, or none.
/// A mistake in a module it imports is shown at that import, with the module's own place in the message.
fn diagnostics(s: &Sources, uri: &str, version: i32) -> String {
    use crate::check::Loc;
    let found = match &s.refused {
        Some(r) => Some((Loc::At(r.at), r.message.clone())),
        None => match crate::search::check_reported(&s.files) {
            Err((r, _)) => Some((r.loc, r.message)),
            // What the compiler checks next: no grant leaves its scope.
            Ok(checked) => crate::capture::check(&checked.unit.src).err().map(|r| (Loc::At(r.at), crate::syntax::modules::shown(&s.files, &r.message))),
        },
    };
    let item = match found {
        None => String::new(),
        Some((loc, message)) => {
            let texts: Vec<(&str, bool)> = s.files.iter().map(|f| (f.1.as_str(), f.2)).collect();
            let zero = Position { line: 0, character: 0 };
            let (range, message) = match diagnostic::target(loc, &texts) {
                Ok(diagnostic::Target::Source { file, range, .. }) if file == s.user => (range, message),
                Ok(diagnostic::Target::Source { file, range, .. }) => {
                    let line = crate::syntax::modules::import_line(&s.files[s.user].1, &s.files[file].0).unwrap_or(0);
                    let end = s.files[s.user].1.lines().nth(line as usize).map_or(0, |l| l.encode_utf16().count() as u32);
                    let at = if line == 0 && s.files[file].2 { zero..zero } else { Position { line, character: 0 }..Position { line, character: end } };
                    (at, format!("{}:{}:{}: {message}", s.files[file].0, range.start.line + 1, range.start.character + 1))
                }
                _ => (zero..zero, message),
            };
            format!(r#"{{"range":{},"severity":1,"source":"gaucho","message":{}}}"#, range_json(range.start, range.end), quote(&message))
        }
    };
    format!(r#"{{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{{"uri":{},"version":{version},"diagnostics":[{item}]}}}}"#, quote(uri))
}

/// Every open document's text by its path.
fn opened(co: &Coordinator, versions: &HashMap<String, i32>) -> HashMap<String, String> {
    versions.keys().filter_map(|u| Some((path_of(u), co.text(u)?.to_string()))).collect()
}

// ---------------------------------------------------------------- holes
/// The hole (?name or a bare ?) under or just before the cursor, outside text and comments: its byte
/// range, its text and its 1-based line and column.
fn hole_at(text: &str, at: Position) -> Option<(usize, usize, String, u32, u32)> {
    let cursor = edit::offset(text, at).ok()?;
    let line_start = text[..cursor].rfind(['\n', '\r']).map(|i| i + 1).unwrap_or(0);
    let line_end = text[line_start..].find(['\n', '\r']).map(|i| line_start + i).unwrap_or(text.len());
    let line = &text[line_start..line_end];
    let (mut in_text, mut i) = (false, 0);
    let b = line.as_bytes();
    while i < b.len() {
        match b[i] {
            b'"' => in_text = !in_text,
            b'\\' if in_text => i += 1,
            b'-' if !in_text && b.get(i + 1) == Some(&b'-') && b.get(i + 2) != Some(&b'>') => return None,
            b'?' if !in_text => {
                let mut j = i + 1;
                while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'\'') {
                    j += 1;
                }
                let (s, e) = (line_start + i, line_start + j);
                if s <= cursor && cursor <= e {
                    let col = line[..i].chars().count() as u32 + 1;
                    return Some((s, e, text[s..e].to_string(), at.line + 1, col));
                }
                i = j;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// A fill as it goes in the hole's place: in parentheses unless it is one word or the whole right side.
fn placed(text: &str, s: usize, e: usize, fill: &str) -> String {
    let before = text[..s].trim_end();
    let rest = &text[e..];
    let after = rest[..rest.find(['\n', '\r']).unwrap_or(rest.len())].trim();
    if !fill.contains(' ') || ((before.ends_with('=') || before.ends_with("->")) && after.is_empty()) {
        fill.to_string()
    } else {
        format!("({fill})")
    }
}

/// The fills of the hole at LINE:COL in this snapshot, searched in this process; stopped when `cancel` is raised.
fn fill_search(s: &Sources, seq: u64, line: u32, col: u32, cancel: &Arc<AtomicBool>) -> Result<Vec<String>, String> {
    let flag = std::env::temp_dir().join(format!("gaucho-lsp-{}-{seq}.cancel", std::process::id()));
    let _ = std::fs::remove_file(&flag);
    let done = Arc::new(AtomicBool::new(false));
    // The search reads a cancel file; this watcher writes it when the coordinator raises cancel.
    let watcher = {
        let (done, flag, cancel) = (done.clone(), flag.clone(), cancel.clone());
        thread::spawn(move || {
            while !done.load(Ordering::Acquire) {
                if cancel.load(Ordering::Acquire) {
                    let _ = std::fs::write(&flag, b"");
                    return;
                }
                thread::sleep(Duration::from_millis(5));
            }
        })
    };
    let o = crate::search::Options { cost: 5, limit: 5, budget: 1_000_000, cancel: Some(flag.to_string_lossy().into_owned()), abilities: Default::default() };
    let found = crate::search::fills_at(&s.files, &o, s.user, line, col);
    done.store(true, Ordering::Release);
    let _ = watcher.join();
    let _ = std::fs::remove_file(&flag);
    if cancel.load(Ordering::Acquire) {
        return Err(String::from("stopped"));
    }
    if let Some(r) = &s.refused {
        return Err(r.message.clone());
    }
    match found {
        None => Err(String::from("no hole at this place")),
        Some(f) => Ok(f.fills.into_iter().map(|(_, e)| e).collect()),
    }
}

/// The edit for a chosen fill, only if the document is still the version the fill was offered for and the
/// hole is still there; otherwise why not. The edit names that version, so the editor checks it once more.
fn fill_edit(co: &Coordinator, versions: &HashMap<String, i32>, uri: &str, version: i32, at: Position, hole: &str, put: &str) -> Result<String, String> {
    let (Some(text), Some(now)) = (co.text(uri), versions.get(uri)) else {
        return Err(String::from("the document is not open"));
    };
    if *now != version {
        return Err(format!("the document changed since this fill was offered (version {version}, now {now}); ask again"));
    }
    let s = edit::offset(text, at).map_err(|e| format!("{e:?}"))?;
    if !text[s..].starts_with(hole) || text[s + hole.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '\'') {
        return Err(format!("{hole} is no longer at this place"));
    }
    let b = position(text, s + hole.len()).map_err(|e| format!("{e:?}"))?;
    Ok(format!(
        r#"{{"documentChanges":[{{"textDocument":{{"uri":{},"version":{version}}},"edits":[{{"range":{},"newText":{}}}]}}]}}"#,
        quote(uri), range_json(at, b), quote(put)))
}

// ---------------------------------------------------------------- the loop
enum Event {
    Bytes(Vec<u8>),
    Eof,
    Done(u64, Result<String, String>),
}

fn send(out: &mut impl Write, body: &str) {
    let _ = out.write_all(&wire::frame(body));
    let _ = out.flush();
}

fn id_of(j: &J) -> Option<Id> {
    match j {
        J::Num(_) => j.int().map(Id::Num),
        J::Str(s) => Some(Id::Str(s.clone())),
        _ => None,
    }
}

/// Serve one editor on stdin and stdout until it says exit; `libs` are the library sources (name, text)
/// every document is checked with. Returns the process exit status.
pub fn serve(libs: Vec<(String, String)>) -> i32 {
    let libs = Arc::new(libs);
    let (tx, rx) = mpsc::channel::<Event>();
    let feed = tx.clone();
    thread::spawn(move || {
        let mut stdin = std::io::stdin();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match stdin.read(&mut buf) {
                Ok(0) | Err(_) => {
                    let _ = feed.send(Event::Eof);
                    return;
                }
                Ok(n) => {
                    let _ = feed.send(Event::Bytes(buf[..n].to_vec()));
                }
            }
        }
    });
    let mut out = std::io::stdout();
    let mut wire = wire::Reader::new(wire::Limits::default());
    let mut co = Coordinator::new(16);
    let mut versions: HashMap<String, i32> = HashMap::new();
    // The files each open document was last checked with, by path; None when one it imports was not found.
    let mut uses: HashMap<String, Option<Vec<String>>> = HashMap::new();
    let (mut initialized, mut shut) = (false, false);
    let mut applies = 0u64;
    while let Ok(ev) = rx.recv() {
        match ev {
            Event::Done(seq, res) => match co.finish(seq, res) {
                Some(r) => send(&mut out, &reply(r)),
                None => eprintln!("gaucho lsp: dropped a late search result (request {seq}): already answered"),
            },
            Event::Eof => {
                eprintln!("gaucho lsp: input ended without exit");
                return 1;
            }
            Event::Bytes(b) => wire.feed(&b),
        }
        loop {
            let msg = match wire.next() {
                Ok(Some(m)) => m,
                Ok(None) => break,
                Err(e) => {
                    eprintln!("gaucho lsp: input refused: {e:?}");
                    return 1;
                }
            };
            let Some(j) = parse(&msg) else {
                send(&mut out, r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"parse error"}}"#);
                continue;
            };
            if j.get("method").is_none() {
                // The editor's answer to one of our requests (workspace/applyEdit): nothing to do.
                continue;
            }
            let method = j.get("method").and_then(J::str).unwrap_or("").to_string();
            let id = j.get("id").and_then(id_of);
            let params = j.get("params").cloned().unwrap_or(J::Null);
            if method == "exit" {
                return if shut { 0 } else { 1 };
            }
            let uri = params.path(&["textDocument", "uri"]).and_then(J::str).unwrap_or("").to_string();
            let Some(id) = id else {
                // Notifications are never answered; an open or change is checked and its diagnostics sent.
                if !initialized {
                    continue;
                }
                let version = params.path(&["textDocument", "version"]).and_then(J::int).unwrap_or(0) as i32;
                let replies = match method.as_str() {
                    "textDocument/didOpen" => {
                        let text = params.path(&["textDocument", "text"]).and_then(J::str).unwrap_or("").to_string();
                        co.open(&uri, version, text).map(|_| Vec::new())
                    }
                    "textDocument/didChange" => {
                        let mut changes = Vec::new();
                        if let Some(J::Arr(cs)) = params.get("contentChanges") {
                            for c in cs {
                                let range = c.get("range").and_then(|r| Some(pos(r.get("start")?)?..pos(r.get("end")?)?));
                                changes.push(Change { range, text: c.get("text").and_then(J::str).unwrap_or("").to_string() });
                            }
                        }
                        co.change(&uri, version, &changes)
                    }
                    "textDocument/didClose" => {
                        versions.remove(&uri);
                        co.close(&uri)
                    }
                    "$/cancelRequest" => Ok(params.get("id").and_then(id_of).and_then(|i| co.cancel(&i)).into_iter().collect()),
                    _ => Ok(Vec::new()),
                };
                match replies {
                    Ok(rs) => {
                        rs.into_iter().for_each(|r| send(&mut out, &reply(r)));
                        let edited = method == "textDocument/didOpen" || method == "textDocument/didChange";
                        if edited {
                            versions.insert(uri.clone(), version);
                        } else if method == "textDocument/didClose" {
                            uses.remove(&uri);
                        } else {
                            continue;
                        }
                        // This document first, then the open ones that import it.
                        let changed = path_of(&uri);
                        let mut again: Vec<String> = uses.iter().filter(|(u, files)| **u != uri && files.as_ref().map_or(true, |f| f.contains(&changed))).map(|(u, _)| u.clone()).collect();
                        again.sort();
                        if edited {
                            again.insert(0, uri.clone());
                        }
                        let open = opened(&co, &versions);
                        for u in again {
                            if let (Some(text), Some(v)) = (co.text(&u), versions.get(&u)) {
                                let s = sources(&libs, &open, &u, text);
                                send(&mut out, &diagnostics(&s, &u, *v));
                                let files = s.files.iter().filter(|f| !f.2).map(|f| format!("{}{}", s.root, f.0)).collect();
                                uses.insert(u, if s.refused.is_some() { None } else { Some(files) });
                            }
                        }
                    }
                    Err(e) => eprintln!("gaucho lsp: {method} refused: {e:?}"),
                }
                continue;
            };
            if shut {
                send(&mut out, &error(&id, -32600, "shut down"));
                continue;
            }
            let action = method == "textDocument/codeAction";
            match method.as_str() {
                "initialize" if !initialized => {
                    initialized = true;
                    send(&mut out, &result(&id, r#"{"capabilities":{"textDocumentSync":2,"completionProvider":{"triggerCharacters":["?"]},"codeActionProvider":{"codeActionKinds":["quickfix"]},"executeCommandProvider":{"commands":["gaucho.fill"]}},"serverInfo":{"name":"gaucho","version":"0.1"}}"#));
                }
                _ if !initialized => send(&mut out, &error(&id, -32002, "not initialized")),
                "shutdown" => {
                    shut = true;
                    send(&mut out, &result(&id, "null"));
                }
                "workspace/executeCommand" => {
                    let args = match params.get("arguments") {
                        Some(J::Arr(a)) if params.get("command").and_then(J::str) == Some("gaucho.fill") && a.len() == 6 => a.clone(),
                        _ => {
                            send(&mut out, &error(&id, -32602, "unknown command"));
                            continue;
                        }
                    };
                    let (u, v, l, c, hole, put) = (args[0].str(), args[1].int(), args[2].int(), args[3].int(), args[4].str(), args[5].str());
                    let (Some(u), Some(v), Some(l), Some(c), Some(hole), Some(put)) = (u, v, l, c, hole, put) else {
                        send(&mut out, &error(&id, -32602, "malformed fill"));
                        continue;
                    };
                    match fill_edit(&co, &versions, u, v as i32, Position { line: l as u32, character: c as u32 }, hole, put) {
                        Err(why) => send(&mut out, &error(&id, -32801, &why)),
                        Ok(edit) => {
                            applies += 1;
                            send(&mut out, &format!(r#"{{"jsonrpc":"2.0","id":"gaucho-apply-{applies}","method":"workspace/applyEdit","params":{{"label":{},"edit":{edit}}}}}"#, quote(&format!("Fill {hole}"))));
                            send(&mut out, &result(&id, "null"));
                        }
                    }
                }
                "textDocument/completion" | "textDocument/codeAction" => {
                    let at = if action { params.path(&["range", "start"]).and_then(pos) } else { params.get("position").and_then(pos) };
                    let Some(at) = at else {
                        send(&mut out, &error(&id, -32602, "no position"));
                        continue;
                    };
                    let Some(text) = co.text(&uri).map(str::to_string) else {
                        send(&mut out, &error(&id, -32602, "document not open"));
                        continue;
                    };
                    let Some((s, e, hole, line, col)) = hole_at(&text, at) else {
                        send(&mut out, &result(&id, "[]"));
                        continue;
                    };
                    let ticket = match co.request(id.clone(), &uri) {
                        Ok(t) => t,
                        Err(requests::Refused::DuplicateId) => {
                            send(&mut out, &error(&id, -32600, "request id already in use"));
                            continue;
                        }
                        Err(requests::Refused::Busy) => {
                            send(&mut out, &error(&id, requests::SERVER_BUSY, "too many searches"));
                            continue;
                        }
                        Err(r) => {
                            send(&mut out, &error(&id, -32602, &format!("{r:?}")));
                            continue;
                        }
                    };
                    let (libs, done, uri, open) = (libs.clone(), tx.clone(), uri.clone(), opened(&co, &versions));
                    thread::spawn(move || {
                        let snap = ticket.snapshot;
                        let found = fill_search(&sources(&libs, &open, &uri, snap.text()), ticket.seq, line, col, &ticket.cancel);
                        let res = found.and_then(|fills| {
                            let a = position(snap.text(), s).map_err(|e| format!("{e:?}"))?;
                            let b = position(snap.text(), e).map_err(|e| format!("{e:?}"))?;
                            let mut items = Vec::new();
                            for f in fills {
                                let put = placed(snap.text(), s, e, &f);
                                // The guard checks the hole is where the snapshot says.
                                snap.suggest(a..b, &hole, put.clone()).map_err(|e| format!("{e:?}"))?;
                                if action {
                                    // No edit inside the action: the server checks the document again when it is chosen.
                                    let title = quote(&format!("Fill {hole} with {f}"));
                                    let args = format!("[{},{},{},{},{},{}]", quote(&snap.uri), snap.version, a.line, a.character, quote(&hole), quote(&put));
                                    items.push(format!(r#"{{"title":{title},"kind":"quickfix","command":{{"title":{title},"command":"gaucho.fill","arguments":{args}}}}}"#));
                                } else {
                                    items.push(format!(r#"{{"label":{},"kind":1,"textEdit":{{"range":{},"newText":{}}}}}"#, quote(&f), range_json(a, b), quote(&put)));
                                }
                            }
                            Ok(format!("[{}]", items.join(",")))
                        });
                        let _ = done.send(Event::Done(ticket.seq, res));
                    });
                }
                _ => send(&mut out, &error(&id, -32601, "method not found")),
            }
        }
    }
    1
}
