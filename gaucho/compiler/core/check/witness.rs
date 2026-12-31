// witness LIBRARY_DIR BUNDLES_DIR SAID_DIR PARTS FILE...
// Each file with the library and the modules it needs, through the frozen compiler. An accepted program is written
// to BUNDLES_DIR/PART/NAME for main.gh to read, and its bodies, resolved by the frozen bindings.rs, to
// SAID_DIR/PART/NAME: a line for each body, by name, then its slots; then what main reaches, by the frozen
// linked.rs, or the capture pass's refusal. A program the checker refuses is kept with its refusal instead; a file
// whose modules cannot be read is counted and left out.
#![allow(dead_code)]
mod bindings;
mod capture;
mod check;
mod linked;
mod lower;
mod optimise;
mod specialise;
mod syntax;
use bindings::{Binder, Ref};
use check::{Checker, FlatPat, Loc, Refused, Target, C};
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

fn refused(at: Option<syntax::At>, message: &str) -> String {
    let (f, l, c) = at.map_or((0, 0, 0), |a| (a.file as usize, a.line as usize, a.col as usize));
    format!("refused {f}:{l}:{c} {message}\n")
}

/// The variables of a body in the order they are written.
fn vars(c: &Checker, e: usize, out: &mut Vec<usize>) {
    match &c.unit.core[e].0 {
        C::Var(_) => out.push(e),
        C::App(f, xs) => { vars(c, *f, out); xs.iter().for_each(|x| vars(c, *x, out)); }
        C::Lam(_, b) => vars(c, *b, out),
        C::Let(_, a, b) | C::Seq(a, b) | C::Op(_, a, b) => { vars(c, *a, out); vars(c, *b, out); }
        C::If(a, b, d) => { vars(c, *a, out); vars(c, *b, out); vars(c, *d, out); }
        C::Match(x, arms) => { vars(c, *x, out); arms.iter().for_each(|(_, b): &(FlatPat, usize)| vars(c, *b, out)); }
        _ => {}
    }
}

fn reached(c: &mut Checker, files: &[(String, String, bool)]) -> String {
    let graph = match linked::link(c) { Ok(g) => g, Err(e) => return format!("unlinked {e}\n") };
    let head = |id| { let (class, ty) = c.instance_head(id); format!("{class} {ty}") };
    let label = |f: &linked::Function| {
        let mut t = match &f.target {
            Target::Def(n) => n.clone(),
            Target::Method { instance, member } => format!("{}.{}", head(*instance), c.member(*instance, *member).name),
        };
        f.dictionaries.iter().for_each(|&d| write!(t, " [{}]", head(d)).unwrap());
        t
    };
    let mut rows = BTreeMap::new();
    for f in &graph {
        let (mut nodes, mut row) = (Vec::new(), String::new());
        vars(c, f.root, &mut nodes);
        for n in nodes {
            if let (Some(i), Ref::Global(name)) = (f.functions.get(&n), &f.body.refs[&n]) {
                write!(row, " {name}->{};", label(&graph[*i])).unwrap();
            }
        }
        assert!(rows.insert(label(f), row).is_none());
    }
    let names: Vec<String> = graph.iter().map(|f| label(f)).collect();
    rows.iter().fold(String::from("main reaches:\n"), |t, (k, v)| format!("{t}{k} = {v}\n")) + &fused(names, files)
}

/// Each body after the frozen fusion, its planned heads marked, and its calls in last place. The frozen passes
/// rewrite the core in place, so they get a checker of their own.
fn fused(names: Vec<String>, files: &[(String, String, bool)]) -> String {
    let (mut c, mut graph) = match lower::prepare(files) { Ok(x) => x, Err(e) => return format!("fused:\nunprepared {e}\n") };
    let mut plans = Vec::new();
    for i in 0..graph.len() {
        let target = graph[i].target.clone();
        plans.push(match &target {
            Target::Def(name) if !optimise::fusion::run(&c, &target) => lower::optimise_body(&mut c, &mut graph, i, name),
            _ => Ok(Default::default()),
        });
    }
    let mut out = String::from("fused:\n");
    for (i, plan) in plans.iter().enumerate() {
        let f = &graph[i];
        let Ok(p) = plan else {
            writeln!(out, "fusion {} = not: {}", names[i], plan.as_ref().err().unwrap()).unwrap();
            continue;
        };
        let mut body = f.body.clone();
        for (n, r) in body.refs.iter_mut() {
            if let Ref::Global(g) = r {
                for (set, tag) in [(&p.ok, "ok:"), (&p.err, "err:"), (&p.calls, "call:")] {
                    if set.contains(n) { *g = format!("{tag}{g}"); break; }
                }
            }
        }
        let passing = |tag| p.passthrough.values().filter(|t| **t == tag).count();
        let jumps: String = lower::mutual::edges(&c, &graph, i).iter().map(|e| format!("|{}", names[e.target])).collect();
        writeln!(out, "fusion {} = {} pass Ok {} Err {} jumps{jumps}", names[i], bindings::show(&c.unit.core, &body, f.root), passing("Ok"), passing("Err")).unwrap();
    }
    out
}

/// What to say, and how many bodies and reached entries it holds.
fn said(files: &[(String, String, bool)]) -> (String, usize, usize) {
    let mut c = match check::check_sources(files) {
        Ok(c) => c,
        Err((Refused { loc, message }, _)) => return (refused(match loc { Loc::At(a) => Some(a), Loc::Program => None }, &message), 0, 0),
    };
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
    let mut text: String = out.values().cloned().collect();
    let links = match capture::check(&c.unit.src) {
        Err(r) => format!("captures {}", refused(Some(r.at), &syntax::modules::shown(files, &r.message))),
        Ok(()) => reached(&mut c, files),
    };
    text += &links;
    (text, out.len(), links.lines().take_while(|l| *l != "fused:").count() - 1)
}

fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let parts: usize = args[3].parse().unwrap();
    let (mut kept, mut left, mut bodies, mut entries, mut no, mut leaks, mut holes) = (0, 0, 0, 0, 0, 0, 0);
    for path in &args[4..] {
        let Some(files) = sources(&args[0], path) else { left += 1; continue };
        let (text, n, m) = said(&files);
        // Holes and their suggestions belong to the editor's port.
        if text.contains("a program with a hole is not built") { holes += 1; continue }
        let mut bundle = String::new();
        for (name, text, std) in &files {
            write!(bundle, "{} {name} {}\n{text}\n", if *std { "std" } else { "own" }, text.len()).unwrap();
        }
        let name = path.replace('/', "~");
        if text.starts_with("refused") { no += 1 } else if text.contains("\ncaptures refused") { leaks += 1 }
        std::fs::write(format!("{}/{}/{name}", args[1], kept % parts), bundle).unwrap();
        std::fs::write(format!("{}/{}/{name}", args[2], kept % parts), text).unwrap();
        kept += 1;
        bodies += n;
        entries += m;
    }
    println!("{} accepted programs, {bodies} bodies, {entries} entries reached from main; {leaks} of them refused for a capture; {no} programs refused by the checker; left out: {holes} with holes, {left} whose modules cannot be read", kept - no);
}

fn main() {
    std::thread::Builder::new().stack_size(1 << 29).spawn(run).unwrap().join().unwrap();
}
