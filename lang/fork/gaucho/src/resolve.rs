// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Programs that use data types imported by hash (ported from tools/gaucho-versions/calls.rs), checked
//! by Gaucho's own parser and checker.
//!
//! `import old = #a1b2...` (crate::store::lock) makes `Old` a type in the file and `Old.Ctor` its
//! constructors, in expressions and patterns. Each verified object (one data declaration) enters the
//! checker once under a name made from its full SHA-256, so every alias of one object is the same type
//! and two versions of a definition are different types even when both are called Account; a value of
//! one passed where the other is asked is refused naming both full hashes. Aliases are renamed token by
//! token, so every refusal keeps its exact line and column. A canonical object (crate::store::data, no
//! names inside) is decoded in place and named by a names file: `names old #FULL-ID Account` gives
//! old's constructors by position, pinned to the object they were written for, so names written for
//! another version are refused as stale.

use crate::check;
use crate::identity::sha256;
use crate::store::{data, lock};
use crate::syntax::{self, Decl, Tok, TokKind};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// One imported name: its object, the generated name of its type, and each constructor the file may
/// write as Alias.Name with the generated name it stands for.
struct Import {
    id: String,
    ty: String,
    ctors: Vec<(String, String)>,
}

const CANONICAL: &[u8] = b"gaucho-data-v1\0";

/// The tokens of a declaration text joined again, layout dropped: data declarations need none.
fn joined(toks: &[Tok]) -> String {
    let words: Vec<&str> = toks.iter().filter(|t| !matches!(t.kind, TokKind::Newline | TokKind::Indent | TokKind::Dedent | TokKind::End)).map(|t| t.text.as_str()).collect();
    words.join(" ") + "\n"
}

/// `names ALIAS #FULL-ID Ctor0 Ctor1 ...`: the constructor names of a canonical object, by position,
/// pinned to the object they were written for.
fn read_names(path: Option<&String>) -> Result<BTreeMap<String, (String, Vec<String>)>, String> {
    let mut out = BTreeMap::new();
    let Some(path) = path else { return Ok(out) };
    for line in fs::read_to_string(path).map_err(|e| e.to_string())?.lines().filter(|l| !l.trim().is_empty()) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let ["names", alias, id, ctors @ ..] = words.as_slice() else {
            return Err(format!("malformed names line: {line}"));
        };
        let id = id.strip_prefix('#').filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())).ok_or_else(|| format!("names for {alias}: give the full object hash"))?;
        for c in ctors.iter() {
            if !c.starts_with(|ch: char| ch.is_ascii_uppercase()) || !c.chars().all(|ch| ch.is_ascii_alphanumeric()) {
                return Err(format!("names for {alias}: {c} is not a constructor name"));
            }
            if ctors.iter().filter(|x| *x == c).count() > 1 {
                return Err(format!("names for {alias}: {c} is given twice"));
            }
        }
        if out.insert(alias.to_string(), (id.to_owned(), ctors.iter().map(|c| c.to_string()).collect())).is_some() {
            return Err(format!("names for {alias} are given twice"));
        }
    }
    Ok(out)
}

/// The verified imports: per capitalised alias what it names, per object the declarations the checker
/// reads, and what each generated name means in a message.
fn objects(store: &str, aliases: &str, pinned: &str, names_path: Option<&String>, pre: &str)
    -> Result<(BTreeMap<String, Import>, BTreeMap<String, String>, Vec<(String, String)>), String>
{
    let text = fs::read_to_string(aliases).map_err(|e| e.to_string())?;
    let current = lock::lock(Path::new(store), &lock::imports(aliases, &text)?)?;
    if current != fs::read_to_string(pinned).map_err(|e| e.to_string())? {
        return Err("stale import lock".into());
    }
    let mut names = read_names(names_path)?;
    let (mut imports, mut decls, mut back) = (BTreeMap::new(), BTreeMap::new(), Vec::new());
    for line in current.lines().skip(1) {
        let (a, id) = line.split_once(' ').ok_or("malformed lock")?;
        // lock::imports requires a lowercase ASCII initial. Preserve the rest verbatim.
        let initial = (a.as_bytes()[0] - b'a' + b'A') as char;
        let alias = format!("{}{}", initial, &a[1..]);
        if ["Nat", "Text", "Unit", "Bool", "Option", "Result", "Effect", "Io", "List"].contains(&alias.as_str()) {
            return Err(format!("import {a}: {alias} is a built-in type"));
        }
        let bytes = fs::read(Path::new(store).join(id)).map_err(|e| e.to_string())?;
        if sha256::hex(&sha256::digest(&bytes)) != id {
            return Err(format!("corrupt object {id}"));
        }
        let first = !decls.contains_key(id);
        let import = if bytes.starts_with(CANONICAL) {
            // A canonical object has no names: the decoder gives every type and constructor a name made
            // from the object's hash and its slot, and the names file says what the file calls them.
            let decoded = data::declarations(id, &bytes).map_err(|m| format!("{a} #{id}: {m}"))?;
            let p = syntax::parse(&decoded).map_err(|r| format!("#{id}: {}", r.message))?;
            let Some(Decl::Data(_, _, root, _)) = p.decls.first() else {
                return Err(format!("{a} #{id}: no data declaration"));
            };
            let (bound, given) = names.remove(a).ok_or_else(|| format!("{a} #{id} is a canonical object: give its constructor names in the names file"))?;
            if bound != id {
                return Err(format!("stale names for {a}: written for #{bound}, the import is #{id}"));
            }
            if given.len() != root.len() {
                return Err(format!("names for {a} give {} constructor names, #{id} has {}", given.len(), root.len()));
            }
            if first {
                let mut toks = syntax::lex(&decoded).map_err(|r| r.message)?;
                for t in toks.iter_mut() {
                    if t.kind == TokKind::Name && (t.text.starts_with(&format!("D{id}_")) || t.text.starts_with(&format!("C{id}_"))) {
                        t.text = format!("{pre}{}", t.text);
                    }
                }
                decls.insert(id.to_owned(), joined(&toks));
                for (slot, d) in p.decls.iter().enumerate() {
                    if let Decl::Data(_, _, cs, _) = d {
                        let shown = if slot == 0 { format!("{alias} #{id}") } else { format!("#{id} type {slot}") };
                        back.push((format!("{pre}D{id}_{slot}"), shown));
                        for o in 0..cs.len() {
                            let shown = if slot == 0 { format!("{alias}.{} #{id}", given[o]) } else { format!("#{id} constructor {slot}.{o}") };
                            back.push((format!("{pre}C{id}_{slot}_{o}"), shown));
                        }
                    }
                }
            }
            let ctors = given.iter().enumerate().map(|(o, c)| (c.clone(), format!("{pre}C{id}_0_{o}"))).collect();
            Import { id: id.to_owned(), ty: format!("{pre}D{id}_0"), ctors }
        } else {
            if names.remove(a).is_some() {
                return Err(format!("names for {a}: #{id} is source and names its own constructors"));
            }
            let source = String::from_utf8(bytes).map_err(|_| format!("{a} #{id}: neither source nor a canonical object"))?;
            let p = syntax::parse(&source).map_err(|r| format!("#{id}: {}", r.message))?;
            let [Decl::Data(n, _, cs, _)] = p.decls.as_slice() else {
                return Err(format!("{a} #{id}: expected one data declaration"));
            };
            let ctor_names: Vec<String> = cs.iter().map(|c| c.name.clone()).collect();
            let ty = format!("{pre}{id}");
            let ctor = |c: &str| format!("{pre}{id}_{c}");
            if first {
                let mut toks = syntax::lex(&source).map_err(|r| r.message)?;
                let mut after_bar = false;
                for t in toks.iter_mut() {
                    if t.kind == TokKind::Name && after_bar && ctor_names.contains(&t.text) {
                        t.text = ctor(&t.text);
                    } else if t.kind == TokKind::Name && t.text == *n {
                        t.text = ty.clone();
                    }
                    after_bar = t.text == "=" || t.text == "|";
                }
                decls.insert(id.to_owned(), joined(&toks));
                for c in &ctor_names {
                    back.push((ctor(c), format!("{n}.{c} #{id}")));
                }
                back.push((ty.clone(), format!("{n} #{id}")));
            }
            Import { id: id.to_owned(), ty, ctors: ctor_names.iter().map(|c| (c.clone(), ctor(c))).collect() }
        };
        imports.insert(alias, import);
    }
    if let Some(a) = names.keys().next() {
        return Err(format!("names for {a}, which is not imported"));
    }
    // Longest first, so no generated name is read as the start of a longer one.
    back.sort_by(|x, y| y.0.len().cmp(&x.0.len()).then(x.0.cmp(&y.0)));
    Ok((imports, decls, back))
}

/// `Old.Account` becomes `Old_Account` in code only, the same length, so places do not move.
fn qualify<T>(text: &str, alias: &BTreeMap<String, T>) -> String {
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        let code = syntax::code_of(line, false);
        let mut bytes = line.as_bytes().to_vec();
        for (i, _) in code.match_indices('.') {
            let before = code[..i].rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap_or("");
            let start_ok = code[..i - before.len()].chars().last().map_or(true, |c| !(c.is_ascii_alphanumeric() || c == '_' || c == '\''));
            let next_upper = code[i + 1..].chars().next().map_or(false, |c| c.is_ascii_uppercase());
            if start_ok && next_upper && alias.contains_key(before) {
                bytes[i] = b'_';
            }
        }
        out.push_str(&String::from_utf8(bytes).unwrap());
    }
    out
}

fn refusal(at: syntax::At, message: String, files: &[String]) -> String {
    format!("{}: {message}", check::place(check::Loc::At(at), files))
}

fn shown(back: &[(String, String)], s: String) -> String {
    back.iter().fold(s, |s, (from, to)| s.replace(from, to))
}

/// A signature's type as it would be written, each imported type shown by name and full hash.
fn written(p: &syntax::Program, t: usize, back: &[(String, String)]) -> String {
    use syntax::TySyn;
    let atom = |t: usize| {
        let s = written(p, t, back);
        if s.contains(' ') { format!("({s})") } else { s }
    };
    match &p.types[t].0 {
        TySyn::Con(n) => shown(back, n.clone()),
        TySyn::Var(n) => n.clone(),
        TySyn::App(f, a) => format!("{} {}", written(p, *f, back), atom(*a)),
        TySyn::Fun(a, b, e) => {
            let left = if matches!(p.types[*a].0, TySyn::Fun(..)) { format!("({})", written(p, *a, back)) } else { written(p, *a, back) };
            let arrow = e.as_ref().map_or("->".to_string(), |e| format!("->{{{e}}}"));
            format!("{left} {arrow} {}", written(p, *b, back))
        }
    }
}

fn failed(r: check::Refused, back: &[(String, String)], names: &[String]) -> String {
    match r.loc {
        check::Loc::At(at) => refusal(at, shown(back, r.message), names),
        check::Loc::Program => format!("program: {}", shown(back, r.message)),
    }
}

/// TEXT with each (place, length, name) replaced by the name, everything else byte for byte as written.
fn replaced(text: &str, edits: &[(syntax::At, usize, String)]) -> String {
    let (mut out, mut from) = (String::new(), 0);
    for (at, len, name) in edits {
        if let syntax::Place::Bytes { start, .. } = syntax::place(Some(syntax::At { file: 0, ..*at }), &[(text, false)]) {
            out.push_str(&text[from..start as usize]);
            out.push_str(name);
            from = start as usize + len;
        }
    }
    out.push_str(&text[from..]);
    out
}

/// Check FILE (with the library PRELUDE) against the imports in ALIASES, whose lock must still be
/// PINNED; NAMES gives canonical objects' constructor names. The program's signatures as written,
/// imported types shown by name and full hash, or the refusal as one line.
pub fn check(store: &str, aliases: &str, pinned: &str, names_path: Option<&String>, prelude: &str, file: &str) -> Result<Vec<String>, String> {
    whole(store, aliases, pinned, names_path, prelude, file).map(|(sigs, _)| sigs)
}

/// Of the library files at hand, (path, text) in the order they are installed, those `own` is checked with: what
/// check::library says, then the number and text library unless the program, last in `own`, declares a name of theirs.
pub fn library_for(at_hand: &[(String, String)], own: &[(String, String)]) -> Vec<(String, String)> {
    let always = check::library(own);
    let program = own.last().map_or("", |f| f.1.as_str());
    let mut out = Vec::new();
    for f in at_hand {
        let name = f.0.rsplit('/').next().unwrap_or("");
        let wanted = match name {
            "host.gh" => always.contains(&name),
            "integers.gh" | "text.gh" => check::library_wanted(&f.1, program),
            _ => true,
        };
        if wanted {
            out.push(f.clone());
        }
    }
    out
}

/// The library files installed beside PRELUDE, as (path, text) in the order programs are checked with; only
/// PRELUDE itself when it stands alone, as in this repository's own library folder.
fn library(prelude: &str) -> Result<Vec<(String, String)>, String> {
    let dir = prelude.rfind('/').map_or("", |i| &prelude[..i + 1]);
    let mut names = vec![prelude.to_string()];
    if Path::new(&format!("{dir}integers.gh")).exists() {
        for name in ["concurrent.rz", "host.gh", "integers.gh", "text.gh"] {
            names.push(format!("{dir}{name}"));
        }
    }
    let mut out = Vec::new();
    for name in names {
        let text = fs::read_to_string(&name).map_err(|e| format!("{name}: {e}"))?;
        out.push((name, text));
    }
    Ok(out)
}

/// As `check`, and the program as plain Gaucho needing no package: each imported object's declarations once,
/// and its files with imported names replaced by the generated ones, their text and comments as written. A
/// program of one file is one file; one of several modules keeps them, paths from its folder and the program
/// last, with the declarations in a module of their own. Native Gaucho builds it like any other program.
pub fn whole(store: &str, aliases: &str, pinned: &str, names_path: Option<&String>, prelude: &str, file: &str) -> Result<(Vec<String>, Vec<(String, String)>), String> {
    use syntax::modules;
    let at_hand = library(prelude)?;
    let text = fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let read = |p: &str| fs::read_to_string(p).map_err(|e| e.to_string());
    let (own, unread) = match modules::load(file, text, 0, read) {
        Ok(own) => (own, None),
        Err((r, own)) => (own, Some(r)),
    };
    if let Some(r) = unread {
        let names: Vec<String> = own.iter().map(|f| f.0.clone()).collect();
        return Err(refusal(r.at, r.message, &names));
    }
    // A generated name occurs nowhere in the sources, text and comments included.
    let mut pre = String::from("Imported");
    while at_hand.iter().chain(&own).any(|f| f.1.contains(&pre)) {
        pre.push('Z');
    }
    let (alias, decls, back) = objects(store, aliases, pinned, names_path, &pre)?;
    // Read for what they ask of the library once Old.Account is one word.
    let plain: Vec<(String, String)> = own.iter().map(|f| (f.0.clone(), qualify(&f.1, &alias))).collect();
    let libs = library_for(&at_hand, &plain);
    // Files: the library, one per imported object, then the program's own, the program last.
    let mut all: Vec<(String, String, bool)> = libs.iter().map(|f| (f.0.clone(), f.1.clone(), true)).collect();
    all.extend(decls.iter().map(|(id, d)| (format!("#{id}"), d.clone(), true)));
    let first = all.len();
    all.extend(own.iter().map(|f| (f.0.clone(), f.1.clone(), false)));
    let names: Vec<String> = all.iter().map(|f| f.0.clone()).collect();
    let user = (names.len() - 1) as u16;
    let shown = |s: String| shown(&back, modules::shown(&all, &s));
    let mut parser = syntax::Parser::new(Vec::new());
    let mut starts = Vec::new();
    let mut edits: Vec<Vec<(syntax::At, usize, String)>> = Vec::new();
    for (i, (_, text, given)) in all.iter().enumerate() {
        let n = i as u16;
        starts.push(modules::start(&parser.out));
        let toks = if *given {
            syntax::lex_file(text, n).map_err(|r| refusal(r.at, r.message, &names))?
        } else {
            if let Some((s, _, m)) = syntax::safety(text) {
                return Err(refusal(syntax::at_byte(text, s, n), m.to_string(), &names));
            }
            let body = modules::body(text, n).map_err(|r| refusal(r.at, r.message, &names))?;
            let mut toks = syntax::lex_file(&qualify(&body, &alias), n).map_err(|r| refusal(r.at, r.message, &names))?;
            edits.push(renamed(&mut toks, &alias, &back, &names)?);
            check::block_main(toks)
        };
        parser.restart(toks);
        parser.program().map_err(|r| refusal(r.at, shown(r.message), &names))?;
    }
    let sigs: Vec<String> = parser.out.decls.iter().filter_map(|d| match d {
        Decl::Sig(n, s, at) if at.file == user => Some(format!("{n} : {}", written(&parser.out, s.ty, &back))),
        _ => None,
    }).collect();
    let mut program = std::mem::take(&mut parser.out);
    modules::resolve(&mut program, &all, &starts).map_err(|r| refusal(r.at, shown(r.message), &names))?;
    let failed = |r: check::Refused| failed(check::Refused { message: modules::shown(&all, &r.message), ..r }, &back, &names);
    let unit = check::desugar(program).map_err(failed)?;
    let mut c = check::Checker::new(unit, (0..libs.len() as u16).collect());
    c.infer_files = (0..names.len()).filter(|&i| i >= first || (i < libs.len() && names[i].ends_with(".gh"))).map(|i| i as u16).collect();
    c.load().map_err(failed)?;
    c.check_all().map_err(failed)?;
    c.verify("type checking").map_err(failed)?;
    crate::capture::check(&c.unit.src).map_err(|r| refusal(r.at, shown(r.message), &names))?;
    let declared: String = decls.values().map(|d| d.as_str()).collect();
    if own.len() == 1 {
        return Ok((sigs, vec![(own[0].0.clone(), declared + &replaced(&own[0].1, &edits[0]))]));
    }
    let root = file.rfind('/').map_or(0, |i| i + 1);
    let mut module = pre.to_ascii_lowercase();
    while own.iter().any(|f| f.0[root..] == format!("{module}.gh")) {
        module.push('z');
    }
    let mut out = Vec::new();
    let types: Vec<&str> = alias.values().map(|im| im.ty.as_str()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    if !types.is_empty() {
        out.push((format!("{module}.gh"), format!("export ({}(..))\n{declared}", types.join("(..), "))));
    }
    for (f, edits) in own.iter().zip(&edits) {
        // Only the types this file mentions, by themselves or through a constructor.
        let used: Vec<&str> = types.iter().filter(|t| edits.iter().any(|e| alias.values().any(|im| im.ty == **t && (im.ty == e.2 || im.ctors.iter().any(|c| c.1 == e.2))))).copied().collect();
        let import = if used.is_empty() { String::new() } else { format!("import {module} ({}(..))\n", used.join("(..), ")) };
        out.push((f.0[root..].to_string(), import + &replaced(&f.1, edits)));
    }
    Ok((sigs, out))
}

/// Give the imported names among TOKS their generated ones; where each stood, its length and the new name.
fn renamed(toks: &mut [Tok], alias: &BTreeMap<String, Import>, back: &[(String, String)], names: &[String]) -> Result<Vec<(syntax::At, usize, String)>, String> {
    let mut edits = Vec::new();
    for i in 0..toks.len() {
        if toks[i].kind != TokKind::Name {
            continue;
        }
        let at = toks[i].at;
        if i > 0 && toks[i - 1].text == "data" && alias.contains_key(&toks[i].text) {
            return Err(refusal(at, format!("{} is an imported type; choose another name", toks[i].text), names));
        }
        if let Some(im) = alias.get(&toks[i].text) {
            edits.push((at, toks[i].text.len(), im.ty.clone()));
            toks[i].text = im.ty.clone();
        } else if let Some((a, c)) = alias.keys().find_map(|a| toks[i].text.strip_prefix(&format!("{a}_")).map(|c| (a.clone(), c.to_owned()))) {
            let im = &alias[&a];
            let Some((_, generated)) = im.ctors.iter().find(|(x, _)| *x == c) else {
                let label = back.iter().find(|(g, _)| *g == im.ty).map_or(String::new(), |(_, l)| l.clone());
                return Err(refusal(at, format!("{a}.{c}: {label} has no constructor {c}"), names));
            };
            edits.push((at, toks[i].text.len(), generated.clone()));
            toks[i].text = generated.clone();
        }
    }
    Ok(edits)
}
