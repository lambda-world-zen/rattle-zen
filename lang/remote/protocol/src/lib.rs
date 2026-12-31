// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Gaucho Remote wire protocol (deploy/plans/lang/remote.md, steps 2 and 3).
//!
//! Every message is one frame: a big-endian u32 body length, then the body
//! `GHRP`, protocol, core and codec versions (one byte each), a kind byte and
//! the payload. A peer reads the length, refuses it before allocating when it
//! is over its limit, reads the body and refuses trailing bytes. Values are
//! encoded by their type; the type travels beside the value so the receiver
//! compares it with the signature of its own verified definition. A correct
//! digest or a matching type confers no permission: authentication, grants
//! and compilation belong to the caller of this module (T196, T197).
//!
//! Kinds: 0 Hello, 1 Call, 2 Reply, 3 Need (missing definitions by hash),
//! 4 Objects (the bounded dependency reply to one Need).

#[path = "../../../fork/gaucho/src/identity/sha256.rs"]
mod sha256;

use std::fmt;
use std::io::{self, Read};

pub type Hash = [u8; 32];
pub type CallId = [u8; 16];

pub const MAGIC: &[u8; 4] = b"GHRP";
pub const VERSIONS: Versions = Versions { protocol: 2, core: 1, codec: 1 };
const HEADER: usize = 8;

pub fn digest(bytes: &[u8]) -> Hash {
    sha256::digest(bytes)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Versions {
    pub protocol: u8,
    pub core: u8,
    pub codec: u8,
}

/// Why a frame was refused. The stream must be closed after any refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The stream ended inside a frame.
    Truncated,
    /// The frame length is under the header or over the reader's limit.
    Length(u32),
    /// The peer speaks another protocol, core or codec version.
    Version(Versions),
    /// Bytes that are not a frame of this protocol.
    Malformed(&'static str),
    /// A well-formed frame over a receiver bound.
    Limit(&'static str),
    /// A well-formed frame that does not answer what was asked.
    Mismatch(&'static str),
    /// An object whose bytes do not hash to its name.
    Digest(Hash),
    Io(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Refusal::Truncated => write!(f, "frame cut short"),
            Refusal::Length(n) => write!(f, "frame length {n} refused"),
            Refusal::Version(v) => write!(f, "version mismatch: protocol {} core {} codec {}", v.protocol, v.core, v.codec),
            Refusal::Malformed(w) => write!(f, "malformed: {w}"),
            Refusal::Limit(w) => write!(f, "over limit: {w}"),
            Refusal::Mismatch(w) => write!(f, "mismatch: {w}"),
            Refusal::Digest(h) => write!(f, "object {} does not match its bytes", hex(h)),
            Refusal::Io(e) => write!(f, "{e}"),
        }
    }
}

pub fn hex(h: &[u8]) -> String {
    h.iter().map(|b| format!("{b:02x}")).collect()
}

/// Receiver bounds, checked before allocating what they bound.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub frame: u32,
    pub depth: usize,
    /// List elements plus text bytes in one value.
    pub items: usize,
    pub grants: usize,
    pub objects: usize,
    /// Total object bytes in one dependency reply.
    pub object_bytes: usize,
    pub max_ms: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { frame: 1 << 20, depth: 32, items: 65536, grants: 8, objects: 256, object_bytes: 1 << 19, max_ms: 60_000 }
    }
}

/// The types a value may have on the wire: closed, immutable data only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ty {
    Unit,
    Bool,
    Nat,
    Text,
    Pair(Box<Ty>, Box<Ty>),
    Option(Box<Ty>),
    List(Box<Ty>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Unit,
    Bool(bool),
    Nat(u64),
    Text(String),
    Pair(Box<Value>, Box<Value>),
    Option(Option<Box<Value>>),
    List(Vec<Value>),
}

/// What the receiver's verified definition says, never read from the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub root: Hash,
    pub signature: Hash,
    pub input: Ty,
    pub output: Ty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    /// 1: read one immutable object. No other kind exists; the decoder refuses it.
    pub kind: u8,
    pub object: Hash,
    pub max_bytes: u32,
    pub ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub id: CallId,
    pub root: Hash,
    pub signature: Hash,
    pub remaining_ms: u64,
    pub grants: Vec<Grant>,
    pub ty: Ty,
    pub input: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Ok(Ty, Value),
    Failed(u16, String),
    Cancelled,
    /// The receiver cannot say whether the call ran (crash, lost receipt).
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub id: CallId,
    pub outcome: Outcome,
}

/// Definitions the receiver lacks, strictly ascending so the request is canonical.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    pub id: CallId,
    pub hashes: Vec<Hash>,
}

/// The answer to one Need: exactly the asked objects, in the same order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Objects {
    pub id: CallId,
    pub objects: Vec<(Hash, Vec<u8>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Hello { max_frame: u32 },
    Call(Call),
    Reply(Reply),
    Need(Need),
    Objects(Objects),
    /// The caller asks for a fresh call ID. Only the receiver issues them, so it can always tell a
    /// retry from a call whose receipt it no longer has.
    Reserve,
    /// The answer: an ID to use once, or none when the receiver is full.
    Reserved(Option<CallId>),
    /// Stop this call and clean up. Its Reply says how it ended.
    Cancel(CallId),
}

// ---------- encoding ----------

struct Out(Vec<u8>);

impl Out {
    fn u8(&mut self, x: u8) { self.0.push(x); }
    fn u16(&mut self, x: u16) { self.0.extend_from_slice(&x.to_be_bytes()); }
    fn u32(&mut self, x: u32) { self.0.extend_from_slice(&x.to_be_bytes()); }
    fn u64(&mut self, x: u64) { self.0.extend_from_slice(&x.to_be_bytes()); }
    fn bytes(&mut self, b: &[u8]) { self.0.extend_from_slice(b); }
    fn len32(&mut self, n: usize) -> Result<(), Refusal> {
        let n = u32::try_from(n).map_err(|_| Refusal::Limit("length"))?;
        self.u32(n);
        Ok(())
    }
    fn len16(&mut self, n: usize) -> Result<(), Refusal> {
        let n = u16::try_from(n).map_err(|_| Refusal::Limit("count"))?;
        self.u16(n);
        Ok(())
    }
    fn ty(&mut self, t: &Ty) {
        match t {
            Ty::Unit => self.u8(0),
            Ty::Bool => self.u8(1),
            Ty::Nat => self.u8(2),
            Ty::Text => self.u8(3),
            Ty::Pair(a, b) => { self.u8(4); self.ty(a); self.ty(b); }
            Ty::Option(a) => { self.u8(5); self.ty(a); }
            Ty::List(a) => { self.u8(6); self.ty(a); }
        }
    }
    fn value(&mut self, t: &Ty, v: &Value) -> Result<(), Refusal> {
        match (t, v) {
            (Ty::Unit, Value::Unit) => {}
            (Ty::Bool, Value::Bool(b)) => self.u8(*b as u8),
            (Ty::Nat, Value::Nat(n)) => self.u64(*n),
            (Ty::Text, Value::Text(s)) => { self.len32(s.len())?; self.bytes(s.as_bytes()); }
            (Ty::Pair(a, b), Value::Pair(x, y)) => { self.value(a, x)?; self.value(b, y)?; }
            (Ty::Option(_), Value::Option(None)) => self.u8(0),
            (Ty::Option(a), Value::Option(Some(x))) => { self.u8(1); self.value(a, x)?; }
            (Ty::List(a), Value::List(xs)) => {
                self.len32(xs.len())?;
                for x in xs { self.value(a, x)?; }
            }
            _ => return Err(Refusal::Mismatch("value does not have its type")),
        }
        Ok(())
    }
    fn text(&mut self, s: &str) -> Result<(), Refusal> {
        self.len32(s.len())?;
        self.bytes(s.as_bytes());
        Ok(())
    }
}

impl Message {
    fn kind(&self) -> u8 {
        match self {
            Message::Hello { .. } => 0,
            Message::Call(_) => 1,
            Message::Reply(_) => 2,
            Message::Need(_) => 3,
            Message::Objects(_) => 4,
            Message::Reserve => 5,
            Message::Reserved(_) => 6,
            Message::Cancel(_) => 7,
        }
    }

    /// The whole frame, length prefix included. Refuses what a receiver with
    /// `limits` would refuse, so a sender never puts a doomed frame on the wire.
    pub fn encode(&self, limits: &Limits) -> Result<Vec<u8>, Refusal> {
        let mut o = Out(Vec::new());
        o.bytes(MAGIC);
        o.u8(VERSIONS.protocol);
        o.u8(VERSIONS.core);
        o.u8(VERSIONS.codec);
        o.u8(self.kind());
        match self {
            Message::Hello { max_frame } => o.u32(*max_frame),
            Message::Call(c) => {
                o.bytes(&c.id);
                o.bytes(&c.root);
                o.bytes(&c.signature);
                o.u64(c.remaining_ms);
                if c.grants.len() > limits.grants { return Err(Refusal::Limit("grants")); }
                o.u8(c.grants.len() as u8);
                for g in &c.grants {
                    o.u8(g.kind);
                    o.bytes(&g.object);
                    o.u32(g.max_bytes);
                    o.u64(g.ms);
                }
                o.ty(&c.ty);
                o.value(&c.ty, &c.input)?;
            }
            Message::Reply(r) => {
                o.bytes(&r.id);
                match &r.outcome {
                    Outcome::Ok(t, v) => { o.u8(0); o.ty(t); o.value(t, v)?; }
                    Outcome::Failed(code, text) => { o.u8(1); o.u16(*code); o.text(text)?; }
                    Outcome::Cancelled => o.u8(2),
                    Outcome::Unknown => o.u8(3),
                }
            }
            Message::Need(n) => {
                o.bytes(&n.id);
                o.len16(n.hashes.len())?;
                for h in &n.hashes { o.bytes(h); }
            }
            Message::Objects(s) => {
                o.bytes(&s.id);
                o.len16(s.objects.len())?;
                for (h, b) in &s.objects {
                    o.bytes(h);
                    o.len32(b.len())?;
                    o.bytes(b);
                }
            }
            Message::Reserve => {}
            Message::Reserved(None) => o.u8(0),
            Message::Reserved(Some(id)) => { o.u8(1); o.bytes(id); }
            Message::Cancel(id) => o.bytes(id),
        }
        let body = o.0;
        let mut frame = Vec::with_capacity(4 + body.len());
        frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
        frame.extend_from_slice(&body);
        // Decoding our own frame applies every receiver bound once.
        Message::decode(&body, limits)?;
        if body.len() > limits.frame as usize { return Err(Refusal::Length(body.len() as u32)); }
        Ok(frame)
    }

    /// Read one frame from a stream.
    pub fn read(reader: &mut impl Read, limits: &Limits) -> Result<Message, Refusal> {
        let mut len = [0u8; 4];
        fill(reader, &mut len)?;
        let n = u32::from_be_bytes(len);
        if (n as usize) < HEADER || n > limits.frame { return Err(Refusal::Length(n)); }
        let mut body = vec![0u8; n as usize];
        fill(reader, &mut body)?;
        Message::decode(&body, limits)
    }

    /// Decode one frame body (without its length prefix).
    pub fn decode(body: &[u8], limits: &Limits) -> Result<Message, Refusal> {
        let mut i = In { b: body, at: 0, limits, items: 0 };
        if i.take(4)? != MAGIC { return Err(Refusal::Malformed("not a Gaucho Remote frame")); }
        let v = Versions { protocol: i.u8()?, core: i.u8()?, codec: i.u8()? };
        if v != VERSIONS { return Err(Refusal::Version(v)); }
        let m = match i.u8()? {
            0 => Message::Hello { max_frame: i.u32()? },
            1 => {
                let id = i.id()?;
                let root = i.hash()?;
                let signature = i.hash()?;
                let remaining_ms = i.u64()?;
                let count = i.u8()? as usize;
                if count > limits.grants { return Err(Refusal::Limit("grants")); }
                let mut grants = Vec::with_capacity(count);
                for _ in 0..count {
                    let kind = i.u8()?;
                    if kind != 1 { return Err(Refusal::Malformed("unknown grant kind")); }
                    grants.push(Grant { kind, object: i.hash()?, max_bytes: i.u32()?, ms: i.u64()? });
                }
                let ty = i.ty(0)?;
                let input = i.value(&ty)?;
                Message::Call(Call { id, root, signature, remaining_ms, grants, ty, input })
            }
            2 => {
                let id = i.id()?;
                let outcome = match i.u8()? {
                    0 => { let t = i.ty(0)?; let v = i.value(&t)?; Outcome::Ok(t, v) }
                    1 => { let code = i.u16()?; Outcome::Failed(code, i.text()?) }
                    2 => Outcome::Cancelled,
                    3 => Outcome::Unknown,
                    _ => return Err(Refusal::Malformed("unknown outcome")),
                };
                Message::Reply(Reply { id, outcome })
            }
            3 => {
                let id = i.id()?;
                let count = i.u16()? as usize;
                if count == 0 { return Err(Refusal::Malformed("empty need")); }
                if count > limits.objects { return Err(Refusal::Limit("objects")); }
                let mut hashes: Vec<Hash> = Vec::with_capacity(count);
                for _ in 0..count {
                    let h = i.hash()?;
                    if hashes.last().map_or(false, |p| *p >= h) {
                        return Err(Refusal::Malformed("need not strictly ascending"));
                    }
                    hashes.push(h);
                }
                Message::Need(Need { id, hashes })
            }
            4 => {
                let id = i.id()?;
                let count = i.u16()? as usize;
                if count > limits.objects { return Err(Refusal::Limit("objects")); }
                let mut objects: Vec<(Hash, Vec<u8>)> = Vec::with_capacity(count);
                let mut total = 0usize;
                for _ in 0..count {
                    let h = i.hash()?;
                    if objects.last().map_or(false, |p| p.0 >= h) {
                        return Err(Refusal::Malformed("objects not strictly ascending"));
                    }
                    let n = i.u32()? as usize;
                    total = total.saturating_add(n);
                    if total > limits.object_bytes { return Err(Refusal::Limit("object bytes")); }
                    let bytes = i.take(n)?.to_vec();
                    // Verify each digest before anything decodes the object.
                    if digest(&bytes) != h { return Err(Refusal::Digest(h)); }
                    objects.push((h, bytes));
                }
                Message::Objects(Objects { id, objects })
            }
            5 => Message::Reserve,
            6 => Message::Reserved(match i.u8()? {
                0 => None,
                1 => Some(i.id()?),
                _ => return Err(Refusal::Malformed("unknown reservation")),
            }),
            7 => Message::Cancel(i.id()?),
            _ => return Err(Refusal::Malformed("unknown message kind")),
        };
        if i.at != body.len() { return Err(Refusal::Malformed("trailing bytes")); }
        Ok(m)
    }
}

fn fill(reader: &mut impl Read, buf: &mut [u8]) -> Result<(), Refusal> {
    reader.read_exact(buf).map_err(|e| match e.kind() {
        io::ErrorKind::UnexpectedEof => Refusal::Truncated,
        _ => Refusal::Io(e.to_string()),
    })
}

struct In<'a> {
    b: &'a [u8],
    at: usize,
    limits: &'a Limits,
    items: usize,
}

impl<'a> In<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Refusal> {
        if self.b.len() - self.at < n { return Err(Refusal::Truncated); }
        let s = &self.b[self.at..self.at + n];
        self.at += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, Refusal> { Ok(self.take(1)?[0]) }
    fn u16(&mut self) -> Result<u16, Refusal> { Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap())) }
    fn u32(&mut self) -> Result<u32, Refusal> { Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap())) }
    fn u64(&mut self) -> Result<u64, Refusal> { Ok(u64::from_be_bytes(self.take(8)?.try_into().unwrap())) }
    fn hash(&mut self) -> Result<Hash, Refusal> { Ok(self.take(32)?.try_into().unwrap()) }
    fn id(&mut self) -> Result<CallId, Refusal> { Ok(self.take(16)?.try_into().unwrap()) }
    fn count(&mut self, n: usize) -> Result<(), Refusal> {
        self.items = self.items.saturating_add(n);
        if self.items > self.limits.items { return Err(Refusal::Limit("value items")); }
        Ok(())
    }
    fn text(&mut self) -> Result<String, Refusal> {
        let n = self.u32()? as usize;
        self.count(n)?;
        let b = self.take(n)?;
        String::from_utf8(b.to_vec()).map_err(|_| Refusal::Malformed("text is not UTF-8"))
    }
    fn ty(&mut self, depth: usize) -> Result<Ty, Refusal> {
        if depth >= self.limits.depth { return Err(Refusal::Limit("type depth")); }
        Ok(match self.u8()? {
            0 => Ty::Unit,
            1 => Ty::Bool,
            2 => Ty::Nat,
            3 => Ty::Text,
            4 => Ty::Pair(Box::new(self.ty(depth + 1)?), Box::new(self.ty(depth + 1)?)),
            5 => Ty::Option(Box::new(self.ty(depth + 1)?)),
            6 => Ty::List(Box::new(self.ty(depth + 1)?)),
            _ => return Err(Refusal::Malformed("unknown type")),
        })
    }
    // Recursion follows the type, already bounded by `depth`.
    fn value(&mut self, t: &Ty) -> Result<Value, Refusal> {
        Ok(match t {
            Ty::Unit => Value::Unit,
            Ty::Bool => match self.u8()? {
                0 => Value::Bool(false),
                1 => Value::Bool(true),
                _ => return Err(Refusal::Malformed("bool is not 0 or 1")),
            },
            Ty::Nat => Value::Nat(self.u64()?),
            Ty::Text => Value::Text(self.text()?),
            Ty::Pair(a, b) => Value::Pair(Box::new(self.value(a)?), Box::new(self.value(b)?)),
            Ty::Option(a) => match self.u8()? {
                0 => Value::Option(None),
                1 => Value::Option(Some(Box::new(self.value(a)?))),
                _ => return Err(Refusal::Malformed("option tag is not 0 or 1")),
            },
            Ty::List(a) => {
                let n = self.u32()? as usize;
                self.count(n)?;
                // Every element takes at least one byte unless its type is Unit,
                // so a count larger than what is left is refused before allocating.
                if **a != Ty::Unit && n > self.b.len() - self.at {
                    return Err(Refusal::Truncated);
                }
                let mut xs = Vec::with_capacity(if **a == Ty::Unit { 0 } else { n });
                for _ in 0..n { xs.push(self.value(a)?); }
                Value::List(xs)
            }
        })
    }
}

// ---------- receiver checks: what a frame must answer ----------

impl Call {
    /// The receiver accepts a call only for its own verified definition, with
    /// the exact input type, and a deadline inside its bound.
    pub fn check(&self, expect: &Signature, limits: &Limits) -> Result<(), Refusal> {
        if self.root != expect.root { return Err(Refusal::Mismatch("root hash")); }
        if self.signature != expect.signature { return Err(Refusal::Mismatch("signature hash")); }
        if self.ty != expect.input { return Err(Refusal::Mismatch("input type")); }
        if self.remaining_ms == 0 { return Err(Refusal::Mismatch("deadline passed")); }
        if self.remaining_ms > limits.max_ms { return Err(Refusal::Limit("deadline")); }
        Ok(())
    }
}

impl Reply {
    /// The caller accepts a reply only for its own call and result type.
    pub fn check(&self, call: &CallId, expect: &Signature) -> Result<(), Refusal> {
        if &self.id != call { return Err(Refusal::Mismatch("reply to another call")); }
        if let Outcome::Ok(t, _) = &self.outcome {
            if *t != expect.output { return Err(Refusal::Mismatch("result type")); }
        }
        Ok(())
    }
}

impl Need {
    /// The sender serves only the approved graph of this call.
    pub fn check(&self, call: &CallId, approved: &[Hash]) -> Result<(), Refusal> {
        if &self.id != call { return Err(Refusal::Mismatch("need for another call")); }
        if self.hashes.iter().any(|h| !approved.contains(h)) {
            return Err(Refusal::Mismatch("need outside the call's graph"));
        }
        Ok(())
    }
}

impl Objects {
    /// The receiver accepts exactly what it asked for. Digests were verified on decode.
    pub fn check(&self, need: &Need) -> Result<(), Refusal> {
        if self.id != need.id { return Err(Refusal::Mismatch("objects for another call")); }
        if self.objects.len() != need.hashes.len()
            || self.objects.iter().zip(&need.hashes).any(|((h, _), n)| h != n)
        {
            return Err(Refusal::Mismatch("objects are not the ones asked"));
        }
        Ok(())
    }
}
