// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Exact Gaucho sources from a pinned Git commit and tree, offline, read in-process.
//! COMMIT and TREE are full 40-digit SHA-1 ids, never refs or prefixes, and the commit must name exactly
//! TREE. Objects are read from the repository's own files with no git child process: loose objects
//! (zlib, inflated here), and packs (index version 2, pack version 2 or 3, offset and reference deltas).
//! Every object is hashed here again before its bytes are used, so a damaged or substituted object is
//! refused. Alternates, replace refs, grafts and configuration are never read. Nothing is checked out
//! and the work tree is never read, so uncommitted edits cannot reach a store built from it.
//!
//! Drop-in for lang/fork/gaucho/src/store/git.rs (same public API and refusal words); the reader below
//! is tools/gaucho-gitread/reader.rs verbatim, from `pub fn sha1` on, and the check keeps it so.

pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    let mut at = 0;
    while at < msg.len() {
        let block = &msg[at..at + 64];
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let mut a = h[0];
        let mut b = h[1];
        let mut c = h[2];
        let mut d = h[3];
        let mut e = h[4];
        for i in 0..80 {
            let f;
            let k: u32;
            if i < 20 {
                f = (b & c) | (!b & d);
                k = 0x5A827999;
            } else if i < 40 {
                f = b ^ c ^ d;
                k = 0x6ED9EBA1;
            } else if i < 60 {
                f = (b & c) | (b & d) | (c & d);
                k = 0x8F1BBCDC;
            } else {
                f = b ^ c ^ d;
                k = 0xCA62C1D6;
            }
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(w[i]);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        at += 64;
    }
    let mut out = [0u8; 20];
    for i in 0..5 {
        let x = h[i].to_be_bytes();
        out[4 * i] = x[0];
        out[4 * i + 1] = x[1];
        out[4 * i + 2] = x[2];
        out[4 * i + 3] = x[3];
    }
    out
}

pub fn hex(b: &[u8]) -> String {
    let digits = b"0123456789abcdef";
    let mut s = String::new();
    for x in b {
        s.push(digits[(*x >> 4) as usize] as char);
        s.push(digits[(*x & 15) as usize] as char);
    }
    s
}

fn unhex(s: &str) -> Option<[u8; 20]> {
    let b = s.as_bytes();
    if b.len() != 40 {
        return None;
    }
    let mut out = [0u8; 20];
    for i in 0..40 {
        let v = match b[i] {
            b'0'..=b'9' => b[i] - b'0',
            b'a'..=b'f' => b[i] - b'a' + 10,
            _ => return None,
        };
        out[i / 2] = out[i / 2] * 16 + v;
    }
    Some(out)
}

// ---------- inflate (RFC 1951), after zlib's puff.c ----------

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
    nbits: u32,
}

#[derive(Clone)]
struct Huff {
    count: [u16; 16],
    symbol: Vec<u16>,
}

const LBASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEXT: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DBASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DEXT: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

impl<'a> Bits<'a> {
    fn need(&mut self, n: u32) -> Result<u32, String> {
        let mut val = self.bit;
        while self.nbits < n {
            if self.pos >= self.data.len() {
                return Err("compressed data ends early".to_string());
            }
            val |= (self.data[self.pos] as u32) << self.nbits;
            self.pos += 1;
            self.nbits += 8;
        }
        self.bit = if n == 32 { 0 } else { val >> n };
        self.nbits -= n;
        Ok(if n == 32 { val } else { val & ((1u32 << n) - 1) })
    }

    fn decode(&mut self, h: &Huff) -> Result<usize, String> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..16 {
            code |= self.need(1)? as i32;
            let count = h.count[len] as i32;
            if code - count < first {
                return Ok(h.symbol[(index + (code - first)) as usize] as usize);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err("invalid Huffman code".to_string())
    }
}

fn huff(lengths: &[u16]) -> Result<Huff, String> {
    let mut count = [0u16; 16];
    for l in lengths {
        count[*l as usize] += 1;
    }
    let mut left: i32 = 1;
    for len in 1..16 {
        left <<= 1;
        left -= count[len] as i32;
        if left < 0 {
            return Err("over-subscribed Huffman code".to_string());
        }
    }
    let mut offs = [0u16; 16];
    for len in 1..15 {
        offs[len + 1] = offs[len] + count[len];
    }
    let mut symbol = vec![0u16; lengths.len()];
    for (s, l) in lengths.iter().enumerate() {
        if *l != 0 {
            symbol[offs[*l as usize] as usize] = s as u16;
            offs[*l as usize] += 1;
        }
    }
    count[0] = 0;
    Ok(Huff { count, symbol })
}

fn codes(b: &mut Bits, out: &mut Vec<u8>, lit: &Huff, dist: &Huff) -> Result<(), String> {
    loop {
        let sym = b.decode(lit)?;
        if sym < 256 {
            out.push(sym as u8);
        } else if sym == 256 {
            return Ok(());
        } else {
            let s = sym - 257;
            if s >= 29 {
                return Err("invalid length code".to_string());
            }
            let len = LBASE[s] as usize + b.need(LEXT[s] as u32)? as usize;
            let ds = b.decode(dist)?;
            if ds >= 30 {
                return Err("invalid distance code".to_string());
            }
            let d = DBASE[ds] as usize + b.need(DEXT[ds] as u32)? as usize;
            if d > out.len() {
                return Err("distance too far back".to_string());
            }
            let start = out.len() - d;
            for i in 0..len {
                let c = out[start + i];
                out.push(c);
            }
        }
    }
}

// Raw deflate data; returns the bytes and how many input bytes were used.
pub fn inflate(data: &[u8]) -> Result<(Vec<u8>, usize), String> {
    let mut b = Bits { data, pos: 0, bit: 0, nbits: 0 };
    let mut out = Vec::new();
    loop {
        let last = b.need(1)?;
        let kind = b.need(2)?;
        if kind == 0 {
            b.bit = 0;
            b.nbits = 0;
            if b.pos + 4 > data.len() {
                return Err("compressed data ends early".to_string());
            }
            let len = data[b.pos] as usize | (data[b.pos + 1] as usize) << 8;
            let nlen = data[b.pos + 2] as usize | (data[b.pos + 3] as usize) << 8;
            if len != (!nlen & 0xffff) {
                return Err("stored block length check failed".to_string());
            }
            b.pos += 4;
            if b.pos + len > data.len() {
                return Err("compressed data ends early".to_string());
            }
            out.extend_from_slice(&data[b.pos..b.pos + len]);
            b.pos += len;
        } else if kind == 1 {
            let mut l = vec![0u16; 288];
            for i in 0..288 {
                l[i] = if i < 144 { 8 } else if i < 256 { 9 } else if i < 280 { 7 } else { 8 };
            }
            let lit = huff(&l)?;
            let dist = huff(&vec![5u16; 30])?;
            codes(&mut b, &mut out, &lit, &dist)?;
        } else if kind == 2 {
            let nlen = b.need(5)? as usize + 257;
            let ndist = b.need(5)? as usize + 1;
            let ncode = b.need(4)? as usize + 4;
            if nlen > 286 || ndist > 30 {
                return Err("bad dynamic block counts".to_string());
            }
            let mut lens = vec![0u16; 19];
            for i in 0..ncode {
                lens[ORDER[i]] = b.need(3)? as u16;
            }
            let lencode = huff(&lens)?;
            let mut all = vec![0u16; nlen + ndist];
            let mut i = 0;
            while i < nlen + ndist {
                let sym = b.decode(&lencode)?;
                if sym < 16 {
                    all[i] = sym as u16;
                    i += 1;
                } else {
                    let (val, rep) = if sym == 16 {
                        if i == 0 {
                            return Err("repeat with no previous length".to_string());
                        }
                        (all[i - 1], 3 + b.need(2)? as usize)
                    } else if sym == 17 {
                        (0, 3 + b.need(3)? as usize)
                    } else {
                        (0, 11 + b.need(7)? as usize)
                    };
                    if i + rep > nlen + ndist {
                        return Err("too many lengths".to_string());
                    }
                    for _ in 0..rep {
                        all[i] = val;
                        i += 1;
                    }
                }
            }
            if all[256] == 0 {
                return Err("no end-of-block code".to_string());
            }
            let lit = huff(&all[..nlen])?;
            let dist = huff(&all[nlen..])?;
            codes(&mut b, &mut out, &lit, &dist)?;
        } else {
            return Err("invalid block type".to_string());
        }
        if last == 1 {
            return Ok((out, b.pos));
        }
    }
}

fn adler32(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for x in data {
        a = (a + *x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

// A zlib stream: header, deflate data, Adler-32 of the result.
pub fn unzlib(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 6 || data[0] & 15 != 8 || ((data[0] as u32) << 8 | data[1] as u32) % 31 != 0 || data[1] & 0x20 != 0 {
        return Err("not a zlib stream".to_string());
    }
    let (out, used) = inflate(&data[2..])?;
    let at = 2 + used;
    if at + 4 > data.len() {
        return Err("zlib checksum missing".to_string());
    }
    let want = u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    if adler32(&out) != want {
        return Err("zlib checksum differs".to_string());
    }
    Ok(out)
}

// ---------- the repository ----------

#[derive(Clone)]
struct Pack {
    idx: Vec<u8>,
    pack: Vec<u8>,
    count: usize,
}

#[derive(Clone)]
pub struct Repo {
    objects: String,
    packs: Vec<Pack>,
    pub loose_read: usize,
    pub packed_read: usize,
    pub ofs_deltas: usize,
    pub ref_deltas: usize,
}

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn type_name(t: u32) -> &'static str {
    match t {
        1 => "commit",
        2 => "tree",
        3 => "blob",
        4 => "tag",
        _ => "unknown",
    }
}

fn varint(d: &[u8], at: &mut usize) -> Result<usize, String> {
    let mut v: usize = 0;
    let mut shift = 0;
    loop {
        if *at >= d.len() || shift > 56 {
            return Err("bad delta header".to_string());
        }
        let c = d[*at];
        *at += 1;
        v |= ((c & 0x7f) as usize) << shift;
        shift += 7;
        if c & 0x80 == 0 {
            return Ok(v);
        }
    }
}

fn apply_delta(base: &[u8], delta: &[u8]) -> Result<Vec<u8>, String> {
    let mut at = 0;
    let src = varint(delta, &mut at)?;
    let dst = varint(delta, &mut at)?;
    if src != base.len() {
        return Err("delta base has the wrong size".to_string());
    }
    let mut out = Vec::with_capacity(dst);
    while at < delta.len() {
        let cmd = delta[at];
        at += 1;
        if cmd & 0x80 != 0 {
            let mut off: usize = 0;
            let mut size: usize = 0;
            for i in 0..4 {
                if cmd & (1 << i) != 0 {
                    if at >= delta.len() {
                        return Err("delta ends early".to_string());
                    }
                    off |= (delta[at] as usize) << (8 * i);
                    at += 1;
                }
            }
            for i in 0..3 {
                if cmd & (0x10 << i) != 0 {
                    if at >= delta.len() {
                        return Err("delta ends early".to_string());
                    }
                    size |= (delta[at] as usize) << (8 * i);
                    at += 1;
                }
            }
            if size == 0 {
                size = 0x10000;
            }
            if off + size > base.len() {
                return Err("delta copies past its base".to_string());
            }
            out.extend_from_slice(&base[off..off + size]);
        } else if cmd != 0 {
            let n = cmd as usize;
            if at + n > delta.len() {
                return Err("delta ends early".to_string());
            }
            out.extend_from_slice(&delta[at..at + n]);
            at += n;
        } else {
            return Err("reserved delta command".to_string());
        }
    }
    if out.len() != dst {
        return Err("delta result has the wrong size".to_string());
    }
    Ok(out)
}

impl Repo {
    pub fn open(path: &str) -> Result<Repo, String> {
        let dotgit = format!("{path}/.git");
        let gitdir = if std::fs::metadata(&dotgit).map(|m| m.is_dir()).unwrap_or(false) {
            dotgit
        } else if std::fs::metadata(format!("{path}/objects")).map(|m| m.is_dir()).unwrap_or(false) {
            path.to_string()
        } else {
            return Err(format!("{path} is not a Git repository"));
        };
        let objects = format!("{gitdir}/objects");
        let mut packs = Vec::new();
        let mut names = Vec::new();
        if let Ok(dir) = std::fs::read_dir(format!("{objects}/pack")) {
            for entry in dir {
                let entry = entry.map_err(|e| e.to_string())?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.ends_with(".idx") {
                    names.push(name);
                }
            }
        }
        names.sort();
        for name in names {
            let stem = &name[..name.len() - 4];
            let idx = std::fs::read(format!("{objects}/pack/{name}")).map_err(|e| format!("{name}: {e}"))?;
            let pack = std::fs::read(format!("{objects}/pack/{stem}.pack")).map_err(|e| format!("{stem}.pack: {e}"))?;
            if idx.len() < 8 + 1024 || idx[0..4] != [0xff, b't', b'O', b'c'] || be32(&idx, 4) != 2 {
                return Err(format!("{name}: not a version 2 pack index"));
            }
            let count = be32(&idx, 8 + 255 * 4) as usize;
            if idx.len() < 8 + 1024 + count * 28 + 40 {
                return Err(format!("{name}: index is cut short"));
            }
            if pack.len() < 32 || &pack[0..4] != b"PACK" || !(be32(&pack, 4) == 2 || be32(&pack, 4) == 3) {
                return Err(format!("{stem}.pack: not a version 2 or 3 pack"));
            }
            if be32(&pack, 8) as usize != count {
                return Err(format!("{stem}.pack: object count differs from its index"));
            }
            packs.push(Pack { idx, pack, count });
        }
        Ok(Repo { objects, packs, loose_read: 0, packed_read: 0, ofs_deltas: 0, ref_deltas: 0 })
    }

    fn find(&self, id: &[u8; 20]) -> Option<(usize, usize)> {
        for (p, pk) in self.packs.iter().enumerate() {
            let idx = &pk.idx;
            let lo0 = if id[0] == 0 { 0 } else { be32(idx, 8 + (id[0] as usize - 1) * 4) as usize };
            let hi0 = be32(idx, 8 + id[0] as usize * 4) as usize;
            let mut lo = lo0;
            let mut hi = hi0;
            let names = 8 + 1024;
            while lo < hi {
                let mid = (lo + hi) / 2;
                let at = names + mid * 20;
                let name = &idx[at..at + 20];
                if name == &id[..] {
                    let offs = names + pk.count * 24;
                    let o = be32(idx, offs + mid * 4);
                    let off = if o & 0x8000_0000 != 0 {
                        let big = names + pk.count * 28 + (o & 0x7fff_ffff) as usize * 8;
                        if big + 8 > idx.len() {
                            return None;
                        }
                        u64::from_be_bytes([idx[big], idx[big + 1], idx[big + 2], idx[big + 3], idx[big + 4], idx[big + 5], idx[big + 6], idx[big + 7]]) as usize
                    } else {
                        o as usize
                    };
                    return Some((p, off));
                }
                if name < &id[..] {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
        }
        None
    }

    // Type and bytes of the packed object at `off`, deltas resolved.
    fn packed(&mut self, p: usize, off: usize, depth: usize) -> Result<(u32, Vec<u8>), String> {
        if depth > 4096 {
            return Err("delta chain too long".to_string());
        }
        let (kind, size, mut at) = {
            let d = &self.packs[p].pack;
            let mut at = off;
            if at + 1 > d.len() - 20 {
                return Err("offset outside the pack".to_string());
            }
            let mut c = d[at];
            at += 1;
            let kind = ((c >> 4) & 7) as u32;
            let mut size = (c & 15) as usize;
            let mut shift = 4;
            while c & 0x80 != 0 {
                if at >= d.len() - 20 || shift > 56 {
                    return Err("bad object header in pack".to_string());
                }
                c = d[at];
                at += 1;
                size |= ((c & 0x7f) as usize) << shift;
                shift += 7;
            }
            (kind, size, at)
        };
        if kind == 6 {
            let base_off = {
                let d = &self.packs[p].pack;
                if at >= d.len() {
                    return Err("bad delta offset".to_string());
                }
                let mut c = d[at];
                at += 1;
                let mut back = (c & 0x7f) as usize;
                while c & 0x80 != 0 {
                    if at >= d.len() || back > (usize::MAX >> 8) {
                        return Err("bad delta offset".to_string());
                    }
                    c = d[at];
                    at += 1;
                    back = ((back + 1) << 7) | (c & 0x7f) as usize;
                }
                if back == 0 || back > off {
                    return Err("delta base outside the pack".to_string());
                }
                off - back
            };
            let delta = self.inflate_at(p, at, size)?;
            let (t, base) = self.packed(p, base_off, depth + 1)?;
            self.ofs_deltas += 1;
            return Ok((t, apply_delta(&base, &delta)?));
        }
        if kind == 7 {
            let mut base_id = [0u8; 20];
            {
                let d = &self.packs[p].pack;
                if at + 20 > d.len() {
                    return Err("bad delta base".to_string());
                }
                base_id.copy_from_slice(&d[at..at + 20]);
            }
            at += 20;
            let delta = self.inflate_at(p, at, size)?;
            let (t, base) = match self.find(&base_id) {
                Some((bp, boff)) => self.packed(bp, boff, depth + 1)?,
                None => {
                    let (t, b) = self.loose(&hex(&base_id))?.ok_or(format!("delta base {} is missing", hex(&base_id)))?;
                    (t, b)
                }
            };
            self.ref_deltas += 1;
            return Ok((t, apply_delta(&base, &delta)?));
        }
        if kind < 1 || kind > 4 {
            return Err(format!("unknown object type {kind} in pack"));
        }
        Ok((kind, self.inflate_at(p, at, size)?))
    }

    fn inflate_at(&self, p: usize, at: usize, size: usize) -> Result<Vec<u8>, String> {
        let body = unzlib(&self.packs[p].pack[at..])?;
        if body.len() != size {
            return Err("packed size differs".to_string());
        }
        Ok(body)
    }

    fn loose(&mut self, id: &str) -> Result<Option<(u32, Vec<u8>)>, String> {
        let path = format!("{}/{}/{}", self.objects, &id[..2], &id[2..]);
        let raw = match std::fs::read(&path) {
            Ok(r) => r,
            Err(_) => return Ok(None),
        };
        let all = unzlib(&raw)?;
        let nul = all.iter().position(|c| *c == 0).ok_or("no header".to_string())?;
        let head = String::from_utf8_lossy(&all[..nul]).into_owned();
        let mut parts = head.split(' ');
        let t = match parts.next() {
            Some("commit") => 1,
            Some("tree") => 2,
            Some("blob") => 3,
            Some("tag") => 4,
            _ => return Err("unknown object type".to_string()),
        };
        let size: usize = parts.next().and_then(|s| s.parse().ok()).ok_or("bad size".to_string())?;
        if parts.next().is_some() || size != all.len() - nul - 1 {
            return Err("size differs from header".to_string());
        }
        self.loose_read += 1;
        Ok(Some((t, all[nul + 1..].to_vec())))
    }

    // The object's bytes, after checking they hash to `id` and it is a `want`.
    pub fn read(&mut self, id: &str, want: &str) -> Result<Vec<u8>, String> {
        let bin = unhex(id).ok_or(format!("invalid object id {id:?}"))?;
        let got = match self.loose(id) {
            Ok(Some(x)) => Some(x),
            Ok(None) => None,
            Err(e) => return Err(format!("corrupt object {id}: {e}")),
        };
        let (t, body) = match got {
            Some(x) => x,
            None => match self.find(&bin) {
                Some((p, off)) => {
                    let r = self.packed(p, off, 0).map_err(|e| format!("corrupt object {id}: {e}"))?;
                    self.packed_read += 1;
                    r
                }
                None => return Err(format!("missing {want} {id}")),
            },
        };
        let mut framed = format!("{} {}", type_name(t), body.len()).into_bytes();
        framed.push(0);
        framed.extend_from_slice(&body);
        let h = hex(&sha1(&framed));
        if h != id {
            return Err(format!("corrupt object {id}: its bytes hash to {h}"));
        }
        if type_name(t) != want {
            return Err(format!("{id} is a {}, not a {want}", type_name(t)));
        }
        Ok(body)
    }
}

// ---- the store's API over the reader ----

type R<T> = Result<T, String>;

pub fn full_id(what: &str, s: &str) -> R<String> {
    let ok = s.len() == 40 && s.bytes().all(|c| (c >= b'0' && c <= b'9') || (c >= b'a' && c <= b'f'));
    if !ok {
        return Err(format!("invalid {what} {s:?}: give the full 40-digit lowercase SHA-1, not a ref or prefix"));
    }
    Ok(s.to_string())
}

/// One repository opened at a commit whose tree was checked.
pub struct Pinned {
    repo: Repo,
    pub commit: String,
    pub tree: String,
}

#[derive(Clone)]
struct Entry {
    mode: String,
    name: String,
    id: String,
}

fn entries(tree: &[u8], id: &str) -> R<Vec<Entry>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < tree.len() {
        let mut sp = i;
        while sp < tree.len() && tree[sp] != b' ' {
            sp += 1;
        }
        let mut nul = sp;
        while nul < tree.len() && tree[nul] != 0 {
            nul += 1;
        }
        if sp >= tree.len() || nul + 21 > tree.len() {
            return Err(format!("malformed tree {id}"));
        }
        let name = String::from_utf8(tree[sp + 1..nul].to_vec()).map_err(|_| format!("tree {id} has a name that is not UTF-8"))?;
        out.push(Entry { mode: String::from_utf8_lossy(&tree[i..sp]).into_owned(), name, id: hex(&tree[nul + 1..nul + 21]) });
        i = nul + 21;
    }
    Ok(out)
}

impl Pinned {
    /// Open `repo` at `commit`, which must name exactly `tree`.
    pub fn open(repo: &str, commit: &str, tree: &str) -> R<Pinned> {
        let commit = full_id("commit", commit)?;
        let tree = full_id("tree", tree)?;
        let mut p = Pinned { repo: Repo::open(repo)?, commit: commit.clone(), tree: tree.clone() };
        let body = p.read(&commit, "commit")?;
        let mut end = 0;
        while end < body.len() && body[end] != b'\n' {
            end += 1;
        }
        let first = &body[..end];
        if first.len() < 5 || &first[..5] != b"tree " {
            return Err(format!("malformed commit {commit}"));
        }
        let t = String::from_utf8_lossy(&first[5..]).into_owned();
        if t != tree {
            return Err(format!("wrong tree: commit {commit} has tree {t}, not {tree}"));
        }
        Ok(p)
    }

    /// The object's bytes, after checking they hash to `id` and it is a `want`.
    fn read(&mut self, id: &str, want: &str) -> R<Vec<u8>> {
        self.repo.read(id, want)
    }

    /// Every tracked .gh file of the tree: (blob id, path, bytes), in tree order.
    pub fn sources(&mut self) -> R<Vec<(String, String, Vec<u8>)>> {
        let mut out = Vec::new();
        let tree = self.tree.clone();
        self.walk(&tree, "", &mut out)?;
        Ok(out)
    }

    fn walk(&mut self, tree: &str, prefix: &str, out: &mut Vec<(String, String, Vec<u8>)>) -> R<()> {
        let body = self.read(tree, "tree")?;
        for e in entries(&body, tree)? {
            let path = format!("{prefix}{}", e.name);
            let gh = path.ends_with(".gh");
            if e.mode == "40000" {
                self.walk(&e.id, &format!("{path}/"), out)?;
            } else if (e.mode == "100644" || e.mode == "100755") && gh {
                let bytes = self.read(&e.id, "blob")?;
                out.push((e.id, path, bytes));
            } else if (e.mode == "120000" || e.mode == "160000") && gh {
                return Err(format!("{path} is a link or submodule, not a source file"));
            }
        }
        Ok(())
    }

    /// The committed bytes of one .gh file.
    pub fn source(&mut self, path: &str) -> R<Vec<u8>> {
        if !path.ends_with(".gh") {
            return Err(format!("{path} is not a Gaucho source (.gh)"));
        }
        let parts: Vec<&str> = path.split('/').collect();
        for p in &parts {
            if p.is_empty() || *p == "." || *p == ".." {
                return Err(format!("invalid path {path:?}"));
            }
        }
        let mut at = self.tree.clone();
        for n in 0..parts.len() {
            let body = self.read(&at, "tree")?;
            let last = n + 1 == parts.len();
            let mut found = None;
            for e in entries(&body, &at)? {
                if e.name == parts[n] {
                    found = Some(e);
                    break;
                }
            }
            match found {
                Some(e) => {
                    if !last && e.mode == "40000" {
                        at = e.id;
                    } else if last && (e.mode == "100644" || e.mode == "100755") {
                        return self.read(&e.id, "blob");
                    } else if last {
                        return Err(format!("{path} is a link or submodule, not a source file"));
                    } else {
                        return Err(format!("{path} is not tracked in tree {}", self.tree));
                    }
                }
                None => return Err(format!("{path} is not tracked in tree {}", self.tree)),
            }
        }
        Err(format!("invalid path {path:?}"))
    }
}
