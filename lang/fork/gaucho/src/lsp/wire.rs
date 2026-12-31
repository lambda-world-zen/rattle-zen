// LSP base protocol framing over stdio: "Content-Length: N\r\n" headers, a blank line,
// then exactly N bytes of UTF-8 JSON. Bounded: a header block over MAX_HEADER bytes or
// a body over MAX_BODY bytes is refused before it is buffered. After any refusal the
// stream cannot be resynchronised, so the reader stays refused.

pub const MAX_HEADER: usize = 8 * 1024;
pub const MAX_BODY: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    HeaderTooLarge,
    BareNewline,
    MalformedHeader,
    MissingLength,
    InvalidLength,
    ConflictingLength,
    RepeatedLength,
    BodyTooLarge,
    BadContentType,
    NotUtf8,
    Truncated,
}

pub struct Limits { pub header: usize, pub body: usize }
impl Default for Limits { fn default() -> Self { Limits { header: MAX_HEADER, body: MAX_BODY } } }

pub struct Reader {
    buf: Vec<u8>,
    limits: Limits,
    body_len: Option<usize>, // set once the header block of the current message is read
    failed: Option<Refusal>,
}

impl Reader {
    pub fn new(limits: Limits) -> Self { Reader { buf: Vec::new(), limits, body_len: None, failed: None } }

    /// Append bytes as they arrive; any split is allowed.
    pub fn feed(&mut self, bytes: &[u8]) { if self.failed.is_none() { self.buf.extend_from_slice(bytes); } }

    /// The next complete message, None if more bytes are needed.
    pub fn next(&mut self) -> Result<Option<String>, Refusal> {
        if let Some(r) = &self.failed { return Err(r.clone()); }
        let r = self.step();
        if let Err(e) = &r { self.failed = Some(e.clone()); self.buf.clear(); }
        r
    }

    /// End of input: refused if a message was cut off.
    pub fn finish(&mut self) -> Result<(), Refusal> {
        if let Some(r) = &self.failed { return Err(r.clone()); }
        if !self.buf.is_empty() || self.body_len.is_some() {
            self.failed = Some(Refusal::Truncated);
            return Err(Refusal::Truncated);
        }
        Ok(())
    }

    fn step(&mut self) -> Result<Option<String>, Refusal> {
        if self.body_len.is_none() {
            let end = match find(&self.buf, b"\r\n\r\n") {
                Some(i) => i,
                None => {
                    if self.buf.len() >= self.limits.header { return Err(Refusal::HeaderTooLarge); }
                    // A bare \n can be refused as soon as it is seen.
                    check_newlines(&self.buf)?;
                    return Ok(None);
                }
            };
            if end + 4 > self.limits.header { return Err(Refusal::HeaderTooLarge); }
            let block = &self.buf[..end];
            check_newlines(block)?;
            let n = parse_headers(block, self.limits.body)?;
            self.buf.drain(..end + 4);
            self.body_len = Some(n);
        }
        let n = self.body_len.unwrap();
        if self.buf.len() < n { return Ok(None); }
        let body: Vec<u8> = self.buf.drain(..n).collect();
        self.body_len = None;
        String::from_utf8(body).map(Some).map_err(|_| Refusal::NotUtf8)
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> { hay.windows(needle.len()).position(|w| w == needle) }

fn check_newlines(b: &[u8]) -> Result<(), Refusal> {
    for (i, &c) in b.iter().enumerate() {
        if c == b'\n' && (i == 0 || b[i - 1] != b'\r') { return Err(Refusal::BareNewline); }
        if c == b'\r' && i + 1 < b.len() && b[i + 1] != b'\n' { return Err(Refusal::BareNewline); }
    }
    Ok(())
}

fn parse_headers(block: &[u8], max_body: usize) -> Result<usize, Refusal> {
    let text = std::str::from_utf8(block).map_err(|_| Refusal::MalformedHeader)?;
    let mut length: Option<usize> = None;
    for line in text.split("\r\n") {
        let colon = line.find(':').ok_or(Refusal::MalformedHeader)?;
        let name = &line[..colon];
        if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
            return Err(Refusal::MalformedHeader);
        }
        let value = line[colon + 1..].trim_matches(|c| c == ' ' || c == '\t');
        if name.eq_ignore_ascii_case("Content-Length") {
            let n = parse_length(value, max_body)?;
            match length {
                None => length = Some(n),
                Some(m) if m == n => return Err(Refusal::RepeatedLength),
                Some(_) => return Err(Refusal::ConflictingLength),
            }
        } else if name.eq_ignore_ascii_case("Content-Type") {
            let mut parts = value.split(';').map(|p| p.trim());
            let mime = parts.next().unwrap_or("");
            if !mime.eq_ignore_ascii_case("application/vscode-jsonrpc") { return Err(Refusal::BadContentType); }
            for p in parts {
                if let Some(cs) = p.strip_prefix("charset=") {
                    let cs = cs.trim_matches('"');
                    if !(cs.eq_ignore_ascii_case("utf-8") || cs.eq_ignore_ascii_case("utf8")) {
                        return Err(Refusal::BadContentType);
                    }
                }
            }
        }
        // Other headers are allowed by the protocol and ignored.
    }
    length.ok_or(Refusal::MissingLength)
}

fn parse_length(v: &str, max_body: usize) -> Result<usize, Refusal> {
    if v.is_empty() || !v.bytes().all(|c| c.is_ascii_digit()) { return Err(Refusal::InvalidLength); }
    let mut n: usize = 0;
    for c in v.bytes() {
        n = n.checked_mul(10).and_then(|n| n.checked_add((c - b'0') as usize)).ok_or(Refusal::BodyTooLarge)?;
        if n > max_body { return Err(Refusal::BodyTooLarge); }
    }
    Ok(n)
}

/// Frame a reply: the length is the UTF-8 byte count, never the character count.
pub fn frame(body: &str) -> Vec<u8> {
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body.as_bytes());
    out
}
