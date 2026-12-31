// Coordinates editor requests that run in the background across open
// documents. Every request is answered exactly once: by its worker, by an
// explicit $/cancelRequest, or by an edit or close of its document. A worker
// that finishes after that is suppressed, even when the editor has reused the
// request id or reopened the file at the same version, because answers are
// matched by an internal ticket and document epoch, never by id or version.
use crate::lsp::edit::{Change, Completion, Document, Refusal, Snapshot};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Id {
    Num(i64),
    Str(String),
}

// LSP error codes.
pub const REQUEST_CANCELLED: i32 = -32800;
pub const CONTENT_MODIFIED: i32 = -32801;
pub const SERVER_BUSY: i32 = -32803;

#[derive(Debug, PartialEq, Eq)]
pub enum Body<T> {
    Ok(T),
    Err(i32, &'static str),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Reply<T> {
    pub id: Id,
    pub body: Body<T>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    NotOpen,
    AlreadyOpen,
    DuplicateId,
    Busy,
    Edit(Refusal),
}

pub struct Ticket {
    pub seq: u64,
    pub cancel: Arc<AtomicBool>,
    pub snapshot: Snapshot,
}

struct Open {
    doc: Document,
    epoch: u64,
}

struct Pending {
    id: Id,
    uri: String,
    epoch: u64,
    cancel: Arc<AtomicBool>,
}

pub struct Coordinator {
    docs: HashMap<String, Open>,
    active: HashMap<u64, Pending>,
    by_id: HashMap<Id, u64>,
    next_seq: u64,
    next_epoch: u64,
    limit: usize,
}

impl Coordinator {
    pub fn new(limit: usize) -> Self {
        Self {
            docs: HashMap::new(),
            active: HashMap::new(),
            by_id: HashMap::new(),
            next_seq: 1,
            next_epoch: 1,
            limit,
        }
    }

    fn epoch(&mut self) -> u64 {
        self.next_epoch += 1;
        self.next_epoch
    }

    pub fn outstanding(&self) -> usize {
        self.active.len()
    }

    pub fn text(&self, uri: &str) -> Option<&str> {
        self.docs.get(uri).map(|o| o.doc.text())
    }

    pub fn open(&mut self, uri: &str, version: i32, text: String) -> Result<(), Refused> {
        if self.docs.contains_key(uri) {
            return Err(Refused::AlreadyOpen);
        }
        let epoch = self.epoch();
        let doc = Document::open(uri.into(), version, text);
        self.docs.insert(uri.into(), Open { doc, epoch });
        Ok(())
    }

    // Answer every outstanding request on this document with `code` and
    // signal its worker to stop.
    fn drop_pending<T>(&mut self, uri: &str, code: i32, why: &'static str) -> Vec<Reply<T>> {
        let mut seqs: Vec<u64> = self
            .active
            .iter()
            .filter(|(_, p)| p.uri == uri)
            .map(|(s, _)| *s)
            .collect();
        seqs.sort();
        seqs.into_iter()
            .map(|s| self.answer(s, Body::Err(code, why)).unwrap())
            .collect()
    }

    fn answer<T>(&mut self, seq: u64, body: Body<T>) -> Option<Reply<T>> {
        let p = self.active.remove(&seq)?;
        p.cancel.store(true, Ordering::Release);
        self.by_id.remove(&p.id);
        Some(Reply { id: p.id, body })
    }

    // A refused notification changes nothing, so its requests keep running.
    pub fn change<T>(
        &mut self,
        uri: &str,
        version: i32,
        changes: &[Change],
    ) -> Result<Vec<Reply<T>>, Refused> {
        let open = self.docs.get_mut(uri).ok_or(Refused::NotOpen)?;
        open.doc.incremental(version, changes).map_err(Refused::Edit)?;
        let epoch = self.epoch();
        self.docs.get_mut(uri).unwrap().epoch = epoch;
        Ok(self.drop_pending(uri, CONTENT_MODIFIED, "document changed"))
    }

    // Applying a completion edits the document like any change.
    pub fn apply<T>(
        &mut self,
        uri: &str,
        edit: &Completion,
        next_version: i32,
    ) -> Result<Vec<Reply<T>>, Refused> {
        let open = self.docs.get_mut(uri).ok_or(Refused::NotOpen)?;
        open.doc.apply(edit, next_version).map_err(Refused::Edit)?;
        let epoch = self.epoch();
        self.docs.get_mut(uri).unwrap().epoch = epoch;
        Ok(self.drop_pending(uri, CONTENT_MODIFIED, "document changed"))
    }

    pub fn close<T>(&mut self, uri: &str) -> Result<Vec<Reply<T>>, Refused> {
        self.docs.remove(uri).ok_or(Refused::NotOpen)?;
        Ok(self.drop_pending(uri, CONTENT_MODIFIED, "document closed"))
    }

    // The worker reads only the snapshot and polls `cancel`.
    pub fn request(&mut self, id: Id, uri: &str) -> Result<Ticket, Refused> {
        let open = self.docs.get(uri).ok_or(Refused::NotOpen)?;
        if self.by_id.contains_key(&id) {
            return Err(Refused::DuplicateId);
        }
        if self.active.len() >= self.limit {
            return Err(Refused::Busy);
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        let snapshot = open.doc.snapshot();
        self.active.insert(
            seq,
            Pending {
                id: id.clone(),
                uri: uri.into(),
                epoch: open.epoch,
                cancel: cancel.clone(),
            },
        );
        self.by_id.insert(id, seq);
        Ok(Ticket { seq, cancel, snapshot })
    }

    // $/cancelRequest: an id that is not outstanding is ignored.
    pub fn cancel<T>(&mut self, id: &Id) -> Option<Reply<T>> {
        let seq = *self.by_id.get(id)?;
        self.answer(seq, Body::Err(REQUEST_CANCELLED, "request cancelled"))
    }

    // The worker's result. None when the request was already answered or its
    // document has moved on; the result is then dropped.
    pub fn finish<T>(&mut self, seq: u64, result: T) -> Option<Reply<T>> {
        let p = self.active.get(&seq)?;
        let current = self.docs.get(&p.uri).map(|o| o.epoch);
        if current != Some(p.epoch) {
            return self.answer(seq, Body::Err(CONTENT_MODIFIED, "document changed"));
        }
        self.answer(seq, Body::Ok(result))
    }
}
