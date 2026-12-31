// Keep one Document per open buffer. A parser supplies the hole span and
// the search pass supplies the checked replacement expression.
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    WrongDocument,
    StaleVersion,
    DifferentSnapshot,
    InvalidRange,
    SplitSurrogate,
    WrongHole,
}

pub struct Document {
    uri: String,
    version: i32,
    text: Arc<str>,
}

// One entry of an LSP didChange notification: a range in the text as left by
// the entries before it, or no range for the whole document.
pub struct Change {
    pub range: Option<Range<Position>>,
    pub text: String,
}

pub struct Completion {
    snapshot: Snapshot,
    bytes: Range<usize>,
    replacement: String,
}

// Zero-based UTF-16 columns. Never clamp an edit to the end of a line.
pub fn offset(text: &str, pos: Position) -> Result<usize, Refusal> {
    let mut start = 0;
    for _ in 0..pos.line {
        let end = start
            + text[start..]
                .find(['\r', '\n'])
                .ok_or(Refusal::InvalidRange)?;
        start = end
            + if text[end..].starts_with("\r\n") {
                2
            } else {
                1
            };
    }
    let mut remaining = pos.character;
    let mut at = start;
    for c in text[start..].chars() {
        if remaining == 0 || matches!(c, '\n' | '\r') {
            break;
        }
        remaining = remaining
            .checked_sub(c.len_utf16() as u32)
            .ok_or(Refusal::SplitSurrogate)?;
        at += c.len_utf8();
    }
    if remaining == 0 {
        Ok(at)
    } else {
        Err(Refusal::InvalidRange)
    }
}

fn in_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '\'')
}

impl Document {
    pub fn open(uri: String, version: i32, text: String) -> Self {
        Self {
            uri,
            version,
            text: text.into(),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn change(&mut self, version: i32, text: String) -> Result<(), Refusal> {
        if version <= self.version {
            return Err(Refusal::StaleVersion);
        }
        self.text = text.into();
        self.version = version;
        Ok(())
    }

    // Apply one didChange notification. Every entry or none: a bad later
    // entry leaves the text and version as they were before the notification.
    pub fn incremental(&mut self, version: i32, changes: &[Change]) -> Result<(), Refusal> {
        if version <= self.version {
            return Err(Refusal::StaleVersion);
        }
        let mut text = self.text.to_string();
        for change in changes {
            match &change.range {
                None => text = change.text.clone(),
                Some(range) => {
                    let start = offset(&text, range.start)?;
                    let end = offset(&text, range.end)?;
                    if start > end {
                        return Err(Refusal::InvalidRange);
                    }
                    text.replace_range(start..end, &change.text);
                }
            }
        }
        self.change(version, text)
    }

    // Capture this before handing the request to a background worker.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            uri: self.uri.clone(),
            version: self.version,
            text: self.text.clone(),
        }
    }

    pub(crate) fn validate(&self, edit: &Snapshot) -> Result<(), Refusal> {
        if edit.uri != self.uri {
            return Err(Refusal::WrongDocument);
        }
        if edit.version != self.version {
            return Err(Refusal::StaleVersion);
        }
        // Reopening can reuse the URI, version and even the same source.
        if !Arc::ptr_eq(&self.text, &edit.text) {
            return Err(Refusal::DifferentSnapshot);
        }
        Ok(())
    }

    // Export only for clients supporting documentChanges. The editor checks
    // this version again on application. Keep the buffer unchanged until didChange.
    pub fn workspace_edit(&self, edit: &Completion) -> Result<String, Refusal> {
        self.validate(&edit.snapshot)?;
        let range = json_range(
            position(&self.text, edit.bytes.start)?..position(&self.text, edit.bytes.end)?,
        );
        let document = format!(
            r#"{{"uri":{},"version":{}}}"#,
            quote(&self.uri),
            self.version
        );
        let change = format!(
            r#"{{"range":{range},"newText":{}}}"#,
            quote(&edit.replacement)
        );
        Ok(format!(
            r#"{{"documentChanges":[{{"textDocument":{document},"edits":[{change}]}}]}}"#
        ))
    }

    pub fn apply(&mut self, edit: &Completion, next_version: i32) -> Result<(), Refusal> {
        self.validate(&edit.snapshot)?;
        if next_version <= self.version {
            return Err(Refusal::StaleVersion);
        }
        let mut updated = self.text.to_string();
        updated.replace_range(edit.bytes.clone(), &edit.replacement);
        self.change(next_version, updated)
    }
}

#[derive(Clone)]
pub struct Snapshot {
    pub(crate) uri: String,
    pub(crate) version: i32,
    text: Arc<str>,
}

impl Snapshot {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn suggest(
        &self,
        span: Range<Position>,
        hole: &str,
        replacement: String,
    ) -> Result<Completion, Refusal> {
        if span.start.line != span.end.line || span.start.character >= span.end.character {
            return Err(Refusal::InvalidRange);
        }
        let start = offset(&self.text, span.start)?;
        let end = offset(&self.text, span.end)?;
        let name = hole.strip_prefix('?').ok_or(Refusal::WrongHole)?;
        if &self.text[start..end] != hole
            || (!name.is_empty()
                && !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_'))
            || !name.chars().all(in_name)
            || self.text[end..].starts_with(in_name)
        {
            return Err(Refusal::WrongHole);
        }
        Ok(Completion {
            snapshot: self.clone(),
            bytes: start..end,
            replacement,
        })
    }
}

// A byte inside a UTF-8 scalar or between CR and LF has no editor position.
pub fn position(text: &str, byte: usize) -> Result<Position, Refusal> {
    let mut prefix = text.get(..byte).ok_or(Refusal::InvalidRange)?;
    if prefix.ends_with('\r') && text[byte..].starts_with('\n') {
        return Err(Refusal::InvalidRange);
    }
    let mut line = 0u32;
    while let Some(i) = prefix.find(['\r', '\n']) {
        line = line.checked_add(1).ok_or(Refusal::InvalidRange)?;
        let rest = &prefix[i..];
        prefix = rest.strip_prefix("\r\n").unwrap_or(&rest[1..]);
    }
    let character = prefix
        .encode_utf16()
        .count()
        .try_into()
        .map_err(|_| Refusal::InvalidRange)?;
    Ok(Position { line, character })
}

pub(crate) fn quote(value: &str) -> String {
    use std::fmt::Write;
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\0'..='\x1f' => write!(out, "\\u{:04x}", c as u32).unwrap(),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn json_range(range: Range<Position>) -> String {
    let point = |p: Position| format!(r#"{{"line":{},"character":{}}}"#, p.line, p.character);
    let start = point(range.start);
    let end = point(range.end);
    format!(r#"{{"start":{start},"end":{end}}}"#)
}
