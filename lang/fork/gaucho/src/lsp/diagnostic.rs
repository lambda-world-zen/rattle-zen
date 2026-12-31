use crate::{lsp::edit::{position, Position, Refusal}, 
    check,

    syntax::{self, Place},
};
use std::ops::Range;

#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    Program,
    Source {
        file: usize,
        library: bool,
        range: Range<Position>,
    },
}

// Supply the same ordered source buffers used for check_sources.
pub fn target(loc: check::Loc, sources: &[(&str, bool)]) -> Result<Target, Refusal> {
    let at = match loc {
        check::Loc::Program => return Ok(Target::Program),
        check::Loc::At(at) => at,
    };
    let (file, library, start, len) = match syntax::place(Some(at), sources) {
        Place::Program => return Err(Refusal::InvalidRange),
        Place::End {
            file,
            library,
            start,
        } => (file, library, start, 0),
        Place::Bytes {
            file,
            library,
            start,
            len,
        } => (file, library, start, len),
    };
    let file = file as usize;
    let text = sources[file].0;
    let end = start.checked_add(len).ok_or(Refusal::InvalidRange)?;
    Ok(Target::Source {
        file,
        library,
        range: position(text, start as usize)?..position(text, end as usize)?,
    })
}

use crate::lsp::edit::{json_range, quote, Document, Snapshot};

// One check owns an ordered set of library buffers followed by the application.
// Preserve the identity of every input until the whole batch can be published.
pub struct Report {
    inputs: Vec<Snapshot>,
    error: Option<(Target, String)>,
}

pub fn inspect(app: Snapshot, mut libraries: Vec<Snapshot>) -> Result<Report, Refusal> {
    let app_index = libraries.len();
    if app_index > u16::MAX as usize {
        return Err(Refusal::InvalidRange);
    }
    libraries.push(app);
    let inputs = libraries;
    let mut seen = std::collections::HashSet::new();
    let mut files = Vec::new();
    for (i, s) in inputs.iter().enumerate() {
        if !seen.insert(&s.uri) {
            return Err(Refusal::WrongDocument);
        }
        files.push((s.uri.clone(), s.text().to_owned(), i != app_index));
    }
    let error = match check::check_sources(&files) {
        Ok(_) => None,
        Err((err, _)) => {
            let texts: Vec<_> = files.iter().map(|f| (f.1.as_str(), f.2)).collect();
            Some((target(err.loc, &texts)?, err.message))
        }
    };
    Ok(Report { inputs, error })
}

impl Report {
    // Call on the editor thread just before sending. Even a successful
    // check may be stale and must then emit no clears.
    pub fn publish(&self, app: &Document, libraries: &[&Document]) -> Result<Vec<String>, Refusal> {
        if libraries.len() + 1 != self.inputs.len() {
            return Err(Refusal::WrongDocument);
        }
        for (doc, s) in libraries
            .iter()
            .copied()
            .chain(std::iter::once(app))
            .zip(&self.inputs)
        {
            doc.validate(s)?;
        }
        let mut batch = Vec::new();
        for (i, s) in self.inputs.iter().enumerate() {
            let item = match &self.error {
                Some((Target::Source { file, range, .. }, message)) if *file == i => format!(
                    r#"{{"range":{},"severity":1,"source":"Gaucho","message":{}}}"#,
                    json_range(range.clone()),
                    quote(message)
                ),
                _ => String::new(),
            };
            batch.push(format!(
                r#"{{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{{"uri":{},"version":{},"diagnostics":[{item}]}}}}"#,
                quote(&s.uri), s.version));
        }
        if let Some((Target::Program, message)) = &self.error {
            batch.push(format!(
                r#"{{"jsonrpc":"2.0","method":"window/showMessage","params":{{"type":1,"message":{}}}}}"#,
                quote(message)));
        }
        Ok(batch)
    }
}
