// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Paired peers and authenticated sessions. Two peers are paired out of band: each holds the other's
//! 32-byte id and one shared 32-byte key. A connection starts with a mutual challenge: the caller names
//! itself, the peer it expects and a fresh nonce; the receiver refuses an unknown caller, another
//! addressee or other versions, and answers with its own nonce and a MAC over both; the caller checks
//! that MAC before it proves itself the same way. Each direction then has its own key derived from both
//! nonces, and every Remote frame travels as a sequence number, the frame and an HMAC-SHA256 of both, so
//! a changed, dropped, replayed or reordered frame, or one from another session, ends the session.
//! This gives authenticity and integrity, not secrecy: the frames themselves are readable on the wire.

use protocol::{digest, hex, Hash, Limits, Message, Refusal, Versions, VERSIONS};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

pub const MAGIC: &[u8; 4] = b"GHRA";
/// Bytes of the caller's hello: magic, three versions, caller id, expected receiver id, nonce.
pub const HELLO: usize = 4 + 3 + 32 + 32 + 32;
const MAC: usize = 32;
/// What `recv` says when nothing at all came within the stream's time; the session is still good.
pub const QUIET: &str = "nothing came";

/// Handshake answers, one byte from the receiver.
pub const OK: u8 = 0;
pub const UNKNOWN_PEER: u8 = 1;
pub const OTHER_VERSIONS: u8 = 2;
pub const NOT_ME: u8 = 3;
pub const PROOF_REFUSED: u8 = 4;

pub fn hmac(key: &Hash, parts: &[&[u8]]) -> Hash {
    let mut k = [0u8; 64];
    k[..32].copy_from_slice(key);
    let mut inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    for p in parts {
        inner.extend_from_slice(p);
    }
    let mut outer: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    outer.extend_from_slice(&digest(&inner));
    digest(&outer)
}

/// Equal without an early exit, so timing does not say how much of a MAC was right.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut b = [0u8; N];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).map_err(|e| format!("no randomness: {e}"))?;
    Ok(b)
}

pub fn unhex(s: &str) -> Option<Hash> {
    let s = s.trim();
    if s.len() != 64 {
        return None;
    }
    let mut h = [0u8; 32];
    for (i, byte) in h.iter_mut().enumerate() {
        *byte = u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(h)
}

/// This peer's id and the pairing table: every peer it accepts, with the key shared with it.
#[derive(Clone)]
pub struct Keys {
    pub me: Hash,
    pub peers: Vec<(Hash, Hash)>,
}

impl Keys {
    fn key(&self, peer: &Hash) -> Option<&Hash> {
        self.peers.iter().find(|(id, _)| id == peer).map(|(_, k)| k)
    }

    /// `DIR/id` holds this peer's id; `DIR/peers` one `ID KEY` line, in hex, per paired peer.
    pub fn load(dir: &Path) -> Result<Keys, String> {
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).map_err(|e| format!("{}: {e}", dir.join(name).display()));
        let me = unhex(&read("id")?).ok_or("id is not 64 hexadecimal digits")?;
        let mut peers = Vec::new();
        let text = match std::fs::read_to_string(dir.join("peers")) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e.to_string()),
        };
        for (n, line) in text.lines().enumerate() {
            let mut w = line.split_whitespace();
            match (w.next().and_then(unhex), w.next().and_then(unhex), w.next()) {
                (Some(id), Some(key), None) => peers.push((id, key)),
                _ => return Err(format!("peers:{}: expected ID KEY", n + 1)),
            }
        }
        Ok(Keys { me, peers })
    }

    /// A fresh id for a peer that has none.
    pub fn init(dir: &Path) -> Result<Hash, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let id: Hash = random()?;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join("id")).map_err(|e| format!("id: {e}"))?;
        writeln!(f, "{}", hex(&id)).map_err(|e| e.to_string())?;
        Ok(id)
    }

    /// Pair two local peers with a fresh shared key (out of band: the key never travels).
    pub fn pair(a: &Path, b: &Path) -> Result<(), String> {
        let (ka, kb) = (Keys::load(a)?, Keys::load(b)?);
        let key: Hash = random()?;
        for (dir, other) in [(a, kb.me), (b, ka.me)] {
            let mut f = std::fs::OpenOptions::new().append(true).create(true).open(dir.join("peers")).map_err(|e| e.to_string())?;
            writeln!(f, "{} {}", hex(&other), hex(&key)).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

fn versions(v: &Versions) -> [u8; 3] {
    [v.protocol, v.core, v.codec]
}

fn io(e: std::io::Error) -> String {
    format!("connection: {e}")
}

/// What both sides MAC: who, to whom, both nonces and the versions.
fn transcript(caller: &Hash, receiver: &Hash, na: &Hash, nb: &Hash) -> Vec<u8> {
    let mut t = Vec::with_capacity(131);
    t.extend_from_slice(caller);
    t.extend_from_slice(receiver);
    t.extend_from_slice(na);
    t.extend_from_slice(nb);
    t.extend_from_slice(&versions(&VERSIONS));
    t
}

/// One authenticated connection. `peer` is who is on the other end, proved by the handshake.
pub struct Session<S> {
    pub(crate) stream: S,
    send_key: Hash,
    recv_key: Hash,
    pub(crate) sent: u64,
    pub(crate) got: u64,
    pub peer: Hash,
    pub limits: Limits,
}

/// A stream whose two directions can be used at once, by two threads.
pub trait Duplex: Read + Write + Send + 'static {
    /// The same connection, once more.
    fn twin(&self) -> std::io::Result<Self>
    where
        Self: Sized;
    /// Give up a read after this long without a byte.
    fn quiet(&self, after: Duration) -> std::io::Result<()>;
    /// End both directions, for every twin.
    fn hang_up(&self);
}

macro_rules! duplex {
    ($t:ty) => {
        impl Duplex for $t {
            fn twin(&self) -> std::io::Result<Self> {
                self.try_clone()
            }
            fn quiet(&self, after: Duration) -> std::io::Result<()> {
                self.set_read_timeout(Some(after))?;
                self.set_write_timeout(Some(after))
            }
            fn hang_up(&self) {
                let _ = self.shutdown(std::net::Shutdown::Both);
            }
        }
    };
}
duplex!(std::net::TcpStream);
duplex!(std::os::unix::net::UnixStream);

impl<S: Duplex> Session<S> {
    /// One half to send with and one to receive with. Each direction has its own key and count, so
    /// neither half can do the other's work.
    pub fn split(self) -> Result<(Session<S>, Session<S>), String> {
        let stream = self.stream.twin().map_err(io)?;
        let half = |stream, send_key, recv_key| Session { stream, send_key, recv_key, sent: self.sent, got: self.got, peer: self.peer, limits: self.limits };
        Ok((half(stream, self.send_key, [0; 32]), half(self.stream, [0; 32], self.recv_key)))
    }
}

/// Open a session to `receiver` as the caller.
pub fn connect<S: Read + Write>(mut stream: S, keys: &Keys, receiver: &Hash, limits: Limits) -> Result<Session<S>, String> {
    let key = *keys.key(receiver).ok_or("that receiver is not paired with this peer")?;
    let na: Hash = random()?;
    let mut hello = Vec::with_capacity(HELLO);
    hello.extend_from_slice(MAGIC);
    hello.extend_from_slice(&versions(&VERSIONS));
    hello.extend_from_slice(&keys.me);
    hello.extend_from_slice(receiver);
    hello.extend_from_slice(&na);
    stream.write_all(&hello).map_err(io)?;
    stream.flush().map_err(io)?;
    let mut status = [0u8; 1];
    stream.read_exact(&mut status).map_err(io)?;
    match status[0] {
        OK => {}
        UNKNOWN_PEER => return Err("refused by the receiver: unknown peer".into()),
        OTHER_VERSIONS => {
            let mut v = [0u8; 3];
            stream.read_exact(&mut v).map_err(io)?;
            return Err(format!("refused by the receiver: it speaks protocol {} core {} codec {}", v[0], v[1], v[2]));
        }
        NOT_ME => return Err("refused by the receiver: it is another peer".into()),
        s => return Err(format!("refused by the receiver: answer {s}")),
    }
    let mut answer = [0u8; 32 + MAC];
    stream.read_exact(&mut answer).map_err(io)?;
    let nb: Hash = answer[..32].try_into().unwrap();
    let t = transcript(&keys.me, receiver, &na, &nb);
    if !same(&answer[32..], &hmac(&key, &[b"GHRA receiver", &t])) {
        return Err("receiver's proof refused: it does not hold the paired key".into());
    }
    stream.write_all(&hmac(&key, &[b"GHRA caller", &t])).map_err(io)?;
    stream.flush().map_err(io)?;
    stream.read_exact(&mut status).map_err(io)?;
    if status[0] != OK {
        return Err("refused by the receiver: proof refused".into());
    }
    Ok(Session {
        stream,
        send_key: hmac(&key, &[b"GHRA caller to receiver", &t]),
        recv_key: hmac(&key, &[b"GHRA receiver to caller", &t]),
        sent: 0,
        got: 0,
        peer: *receiver,
        limits,
    })
}

/// Accept one caller as the receiver. Every refusal is answered before the stream is dropped.
pub fn accept<S: Read + Write>(mut stream: S, keys: &Keys, limits: Limits) -> Result<Session<S>, String> {
    let mut hello = [0u8; HELLO];
    stream.read_exact(&mut hello).map_err(io)?;
    if &hello[..4] != MAGIC {
        return Err("not a Gaucho Remote caller".into());
    }
    let refuse = |stream: &mut S, status: &[u8], why: String| -> Result<Session<S>, String> {
        let _ = stream.write_all(status).and_then(|_| stream.flush());
        Err(why)
    };
    let v = Versions { protocol: hello[4], core: hello[5], codec: hello[6] };
    if v != VERSIONS {
        let mut s = vec![OTHER_VERSIONS];
        s.extend_from_slice(&versions(&VERSIONS));
        return refuse(&mut stream, &s, Refusal::Version(v).to_string());
    }
    let caller: Hash = hello[7..39].try_into().unwrap();
    let addressee: Hash = hello[39..71].try_into().unwrap();
    let na: Hash = hello[71..103].try_into().unwrap();
    if addressee != keys.me {
        return refuse(&mut stream, &[NOT_ME], "the caller expected another peer".into());
    }
    let Some(&key) = keys.key(&caller) else {
        return refuse(&mut stream, &[UNKNOWN_PEER], format!("unknown peer {}", &hex(&caller)[..16]));
    };
    let nb: Hash = random()?;
    let t = transcript(&caller, &keys.me, &na, &nb);
    let mut answer = vec![OK];
    answer.extend_from_slice(&nb);
    answer.extend_from_slice(&hmac(&key, &[b"GHRA receiver", &t]));
    stream.write_all(&answer).map_err(io)?;
    stream.flush().map_err(io)?;
    let mut proof = [0u8; MAC];
    stream.read_exact(&mut proof).map_err(io)?;
    if !same(&proof, &hmac(&key, &[b"GHRA caller", &t])) {
        return refuse(&mut stream, &[PROOF_REFUSED], format!("proof refused for peer {}", &hex(&caller)[..16]));
    }
    stream.write_all(&[OK]).map_err(io)?;
    stream.flush().map_err(io)?;
    Ok(Session {
        stream,
        send_key: hmac(&key, &[b"GHRA receiver to caller", &t]),
        recv_key: hmac(&key, &[b"GHRA caller to receiver", &t]),
        sent: 0,
        got: 0,
        peer: caller,
        limits,
    })
}

impl<S: Read + Write> Session<S> {
    pub fn send(&mut self, m: &Message) -> Result<(), String> {
        let frame = m.encode(&self.limits).map_err(|r| r.to_string())?;
        self.send_frame(&frame)
    }

    /// One encoded Remote frame (length prefix included), sealed with the next sequence number.
    pub(crate) fn send_frame(&mut self, frame: &[u8]) -> Result<(), String> {
        let seq = self.sent.to_be_bytes();
        let mac = hmac(&self.send_key, &[&seq, frame]);
        let n = u32::try_from(8 + frame.len() + MAC).map_err(|_| "frame too long")?;
        let mut out = Vec::with_capacity(4 + n as usize);
        out.extend_from_slice(&n.to_be_bytes());
        out.extend_from_slice(&seq);
        out.extend_from_slice(frame);
        out.extend_from_slice(&mac);
        self.stream.write_all(&out).map_err(io)?;
        self.stream.flush().map_err(io)?;
        self.sent += 1;
        Ok(())
    }

    /// The next frame, refused unless it is authentic, the next in order and a valid Remote frame.
    pub fn recv(&mut self) -> Result<Message, String> {
        let mut len = [0u8; 4];
        // A pause between frames is no fault; one inside a frame is.
        let first = self.stream.read(&mut len[..1]).map_err(|e| match e.kind() {
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => QUIET.to_string(),
            _ => io(e),
        })?;
        if first == 0 {
            return Err(io(std::io::ErrorKind::UnexpectedEof.into()));
        }
        self.stream.read_exact(&mut len[1..]).map_err(io)?;
        let n = u32::from_be_bytes(len) as usize;
        if n < 8 + 4 + MAC || n > self.limits.frame as usize + 4 + 8 + MAC {
            return Err(Refusal::Length(n as u32).to_string());
        }
        let mut b = vec![0u8; n];
        self.stream.read_exact(&mut b).map_err(io)?;
        let (seq, rest) = b.split_at(8);
        let (frame, mac) = rest.split_at(rest.len() - MAC);
        if !same(mac, &hmac(&self.recv_key, &[seq, frame])) {
            return Err("frame refused: not authenticated by this session (altered or foreign)".into());
        }
        if u64::from_be_bytes(seq.try_into().unwrap()) != self.got {
            return Err("frame refused: out of order or replayed".into());
        }
        self.got += 1;
        let mut r = frame;
        let m = Message::read(&mut r, &self.limits).map_err(|e| e.to_string())?;
        if !r.is_empty() {
            return Err(Refusal::Malformed("bytes after the frame").to_string());
        }
        Ok(m)
    }
}
