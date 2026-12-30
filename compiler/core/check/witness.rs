// witness LIBRARY_DIR BUNDLES_DIR SAID_DIR PARTS FILE...
// Each file with the library and the modules it needs, through the frozen compiler. An accepted program is written
// to BUNDLES_DIR/PART/NAME for main.gh to read, and its bodies, resolved by the frozen bindings.rs, to
// SAID_DIR/PART/NAME: a line for each body, by name, then its slots. Refused programs are counted and left out.
#![allow(dead_code)]
mod bindings;
mod check;
mod syntax;
use bindings::Binder;
use std::collections::BTreeMap;
use std::fmt::Write;

fn sources(lib: &str, path: &str) -> Option<Vec<(String, String, bool)>> {
    let text = std::fs::read_to_string(path).ok()?;
    let read = |p: &str| std::fs::read_to_string(p).map_err(|e| e.to_string());
    let own = syntax::modules::load(path, text.clone(), 0, read).ok()?;
    let mut files = Vec::new();
    for name in check::library(&own) {
        let kept = format!("{lib}/{name}");
        files.push((name.to_string(), std::fs::read_to_string(kept).unwrap(), true));
    }
    for name in ["integers.gh", "text.gh"] {
        let contents = std::fs::read_to_string(format!("{lib}/{name}")).unwrap();
        if check::library_wanted(&contents, &text) {
            files.push((name.to_string(), contents, true));
        }
    }
    files.extend(own.into_iter().map(|(name, text)| (name, text, false)));
    Some(files)
}

fn said(files: &[(String, String, bool)]) -> Option<(String, usize)> {
    let mut c = check::check_sources(files).ok()?;
    c.unit.decls.shrink_to_fit();
    let bodies = bindings::resolve_unit(&c.unit).unwrap_or_else(|e| panic!("{e}"));
    let mut roots = Vec::new();
    for d in &c.unit.decls {
        match d {
            check::CDecl::Def(def) => roots.push(def.body),
            check::CDecl::Instance(_, _, members, _) => roots.extend(members.iter().map(|m| m.body)),
            _ => {}
        }
    }
    let mut out = BTreeMap::new();
    for ((name, body), root) in bodies.iter().zip(roots) {
        let mut t = format!("{name} = {}\n", bindings::show(&c.unit.core, body, root));
        for (i, s) in body.slots.iter().enumerate() {
            let kind = match s.binder { Binder::Param => "parameter", Binder::Lam => "lambda", Binder::Let => "let", Binder::Arm => "arm" };
            writeln!(t, "  {i} {kind} {} {}:{}:{}", s.name, s.at.file, s.at.line, s.at.col).unwrap();
        }
        assert!(out.insert(name.clone(), t).is_none(), "{name} twice");
    }
    Some((out.values().cloned().collect(), out.len()))
}

fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let parts: usize = args[3].parse().unwrap();
    let (mut kept, mut left, mut bodies) = (0, 0, 0);
    for path in &args[4..] {
        let Some((files, (text, n))) = sources(&args[0], path).and_then(|f| said(&f).map(|s| (f, s))) else {
            left += 1;
            continue;
        };
        let mut bundle = String::new();
        for (name, text, std) in &files {
            write!(bundle, "{} {name} {}\n{text}\n", if *std { "std" } else { "own" }, text.len()).unwrap();
        }
        let name = path.replace('/', "~");
        std::fs::write(format!("{}/{}/{name}", args[1], kept % parts), bundle).unwrap();
        std::fs::write(format!("{}/{}/{name}", args[2], kept % parts), text).unwrap();
        kept += 1;
        bodies += n;
    }
    println!("{kept} accepted programs, {bodies} bodies; {left} files the frozen compiler refuses left out");
}

fn main() {
    std::thread::Builder::new().stack_size(1 << 29).spawn(run).unwrap().join().unwrap();
}
