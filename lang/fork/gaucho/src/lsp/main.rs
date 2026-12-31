// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

// gaucho lsp on its own, for lsp/check.sh and the editor: the compiler's modules as they are.
//   gaucho-lsp LIBRARY...
// serves one editor on stdin and stdout, checking every document against the given library files.

#![allow(dead_code)]
mod bindings;
mod capture;
mod check;
mod identity;
mod linked;
mod lsp;
mod matrix;
mod resolve;
mod search;
mod store;
mod syntax;

fn main() {
    let mut libs = Vec::new();
    for p in std::env::args().skip(1) {
        match std::fs::read_to_string(&p) {
            Ok(t) => libs.push((std::path::Path::new(&p).file_name().unwrap().to_string_lossy().into_owned(), t)),
            Err(e) => {
                eprintln!("{p}: {e}");
                std::process::exit(1);
            }
        }
    }
    std::process::exit(lsp::serve(libs));
}
