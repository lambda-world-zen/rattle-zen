// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Lowering of checked, linked Gaucho programs to Rattle's Rust dialect, after the
//! rewrites of `optimise`. Covers Nat, Text, Result and Effect run where it is made,
//! unary Nat closures and lists of them; a self call in tail position becomes a loop
//! that evaluates every new argument before any parameter changes. A program outside
//! this subset is refused with the reason, never lowered in part.

use crate::bindings::Ref;
use crate::check::{self, Checker, Target, View, C};
use crate::linked::{self, Function};
use crate::optimise::{fusion, lists, tail};
use crate::syntax::{At, Constraint, Scheme, TySyn};

type R<T> = Result<T, String>;

/// The types of the nodes copied for one concrete version of a generic function, by node.
pub type Views = std::collections::HashMap<usize, View>;

/// The type the checker settled for a node, concrete where the node is a copy.
fn view(c: &Checker, views: &Views, node: usize) -> Option<View> {
    views.get(&node).cloned().or_else(|| c.node_view(node))
}

macro_rules! fail {
    ($($t:tt)*) => { return Err(format!("not lowered yet: {}", format!($($t)*))) };
}
macro_rules! ensure {
    ($c:expr, $($t:tt)*) => { if !$c { fail!($($t)*) } };
}


/// The machine's grants (lang/runtime/host): zhost holds the rules, zgrant opens them once, and adapter()
/// gives each lowering's own values. Added only to a program that uses a host primitive.
const HOST: &str = include_str!("runtime/host.rt");
const GRANTED: &str = include_str!("runtime/glue.rt");

fn uses_host(graph: &[Function]) -> bool {
    graph.iter().any(|f| f.body.refs.iter().any(|(n, r)| matches!(r, Ref::Global(k) if check::host_arity(k).is_some() && !f.functions.contains_key(n))))
}

/// host.gh's constructors with their number of fields, in the order it declares them.
fn host_data(c: &Checker, name: &str) -> Vec<(String, usize)> {
    c.unit.decls.iter().find_map(|d| match d {
        check::CDecl::Data(n, _, ctors, _) if n == name => Some(ctors.iter().map(|k| (k.name.clone(), k.fields.len())).collect()),
        _ => None,
    }).unwrap_or_default()
}

/// The primitives as functions zh_NAME over the enums of host.gh. Result is Rust's in a pure program and
/// D_Result in an Io one.
fn adapter(c: &Checker, io: bool) -> String {
    let numbered = |name: &str, value: &str| -> String {
        host_data(c, name).iter().enumerate().map(|(i, (k, fields))| {
            let end = if *fields == 0 { String::new() } else { format!("({value})") };
            format!("{i} => D_{name}::{k}{end}, ")
        }).collect()
    };
    let (ok, err) = if io { ("D_Result::Ok", "D_Result::Err") } else { ("Ok", "Err") };
    let answer = |t: &str| if io { format!("D_Result<D_HostError, {t}>") } else { format!("Result<{t}, D_HostError>") };
    format!(
        "{HOST}\n{GRANTED}\n\
        fn zh_failed(e: zgrant::Failure) -> D_HostError {{ match e.0 {{ {errors}_ => D_HostError::NotGranted }} }}\n\
        fn zh_answer<T>(r: Result<T, zgrant::Failure>) -> {generic} {{ match r {{ Ok(v) => {ok}(v), Err(e) => {err}(zh_failed(e)) }} }}\n\
        fn zh_output(p: D_Place) -> bool {{ matches!(p, D_Place::Output) }}\n\
        fn zh_kind(k: usize) -> D_Kind {{ match k {{ {kinds}_ => D_Kind::OtherKind }} }}\n\
        fn zh_readFile(_: (), p: D_Place, path: String, most: usize) -> {text} {{ zh_answer(zgrant::read(zh_output(p), path, most)) }}\n\
        fn zh_writeFile(_: (), path: String, text: String) -> {unit} {{ zh_answer(zgrant::write(path, text)) }}\n\
        fn zh_listFolder(_: (), p: D_Place, path: String) -> {entries} {{ zh_answer(zgrant::list(zh_output(p), path).map(|found| {{\n\
            let mut all = D_Entries::NoEntries;\n\
            for (name, kind) in found.into_iter().rev() {{ all = D_Entries::Entry(name, zh_kind(kind), ZRec::new(all)); }}\n\
            all }})) }}\n\
        ",
        errors = numbered("HostError", "e.1"),
        kinds = numbered("Kind", ""),
        generic = answer("T"), text = answer("String"), unit = answer("()"), entries = answer("D_Entries"),
    )
}

/// withFiles around code already lowered with the capability in reach.
fn lend(_name: &str, body: &str, io: bool) -> String {
    let (open, side) = ("files", if io { "D_Result::" } else { "" });
    format!("match zgrant::{open}() {{ Err(e) => {side}Err(zh_failed(e)), Ok(()) => {side}Ok({body}) }}")
}

const UNARY: &str = "std::sync::Arc<dyn Fn(usize) -> usize + Send + Sync>";

fn closure(captures: &[usize], arg: &str, body: String) -> String {
    // Shadow only the linked free slots. Later arguments still read the old frame.
    let mut code = String::from("{ ");
    for slot in captures {
        code.push_str(&format!("let v{slot} = v{slot}.clone(); "));
    }
    code + &format!(
        "let fun: {UNARY} = std::sync::Arc::new(move |{arg}: usize| -> usize {{ {body} }}); fun }}"
    )
}

/// The type of a function that takes these arguments one at a time.
fn arrow(args: &[String], ret: &str, arc: &str) -> String {
    args.iter().rev().fold(ret.to_string(), |r, a| format!("{arc}<dyn Fn({a}) -> {r} + Send + Sync>"))
}

/// Something of several arguments as a value: `given` were evaluated already, `args` are the types of
/// those still to come, one closure each, and `body` is the call once it has them all. A closure can
/// be called many times, so each one keeps its own copy of what the closures inside it need.
fn curry<F: Fn(String) -> String>(given: &[String], args: &[String], ret: &str, arc: &str, body: F) -> String {
    let mut names: Vec<String> = (0..given.len()).map(|i| format!("p{i}")).collect();
    let held = names.len();
    names.extend((0..args.len()).map(|i| format!("a{i}")));
    let mut code = body(names.iter().map(|n| format!("{n}.clone()")).collect::<Vec<_>>().join(", "));
    let mut lets = String::new();
    for (i, value) in given.iter().enumerate() {
        lets.push_str(&format!("let p{i} = {value}; "));
    }
    if args.is_empty() {
        return if given.is_empty() { code } else { format!("{{ {lets}{code} }}") };
    }
    for i in (0..args.len()).rev() {
        let mut keep = String::new();
        if i > 0 {
            for name in &names[..held + i - 1] {
                keep.push_str(&format!("let {name} = {name}.clone(); "));
            }
        }
        code = format!("{keep}{arc}::new(move |a{i}: {}| -> {} {{ {code} }})", args[i], arrow(&args[i + 1..], ret, arc));
    }
    format!("{{ {lets}let f: {} = {code}; f }}", arrow(args, ret, arc))
}

/// The first `count` argument types of a function type the checker settled, and what is left.
fn split(mut v: &View, count: usize) -> Option<(Vec<&View>, &View)> {
    let mut args = vec![];
    while args.len() < count {
        let View::Fun(a, b, _) = v else { return None };
        args.push(a.as_ref());
        v = b;
    }
    Some((args, v))
}

/// How many arguments a primitive that can be a value takes (print cannot: the checker says so).
fn primitive_arity(name: &str) -> Option<usize> {
    if name == "showNat" { Some(1) } else { check::library_arity(name) }
}

/// A data type lowered as a generic Rattle enum D_name: every data type of the program and the
/// library except Result and Effect (Rust's Result) and lists of Nat closures (vectors).
fn user_data<'c>(c: &'c Checker, name: &str) -> Option<(&'c [String], &'c [crate::syntax::Ctor])> {
    data_in(c, name, false)
}

/// In an Io program Result and Effect are data too: there no Effect is fused into a Result.
/// The native side of the standard library (tools/gaucho-std-runtime): integers, bytes and text, and
/// collections, added after the enums to a program that calls any of them.
const LIBRARY: &str = include_str!("runtime/std.rt");

/// The Rattle type of a library type given `arity` arguments; its arguments follow in angle brackets.
fn library_type(name: &str, arity: usize) -> Option<&'static str> {
    Some(match (name, arity) {
        ("U8", 0) => "u8",
        ("U32", 0) => "u32",
        ("U64", 0) => "u64",
        ("I64", 0) => "i64",
        ("Bytes", 0) => "std::sync::Arc<Vec<u8>>",
        ("Array", 1) => "zstd::Array",
        ("Set", 1) => "zstd::Set",
        ("Map", 2) => "zstd::Map",
        _ => return None,
    })
}

/// A call of a library primitive with all its arguments, or None when `name` is not one.
fn library_call(name: &str, given: usize, values: &str) -> Option<String> {
    let arity = check::library_arity(name)?;
    (arity == given).then(|| format!("zstd::{name}({values})"))
}

fn uses_library(graph: &[Function]) -> bool {
    graph.iter().any(|f| f.body.refs.values().any(|r| matches!(r, Ref::Global(k) if check::library_arity(k).is_some())))
}

fn data_in<'c>(c: &'c Checker, name: &str, io: bool) -> Option<(&'c [String], &'c [crate::syntax::Ctor])> {
    if (!io && (name == "Result" || name == "Effect")) || lists::shapes(c).any(|(n, _, _)| n == name) {
        return None;
    }
    c.unit.decls.iter().find_map(|d| match d {
        check::CDecl::Data(n, params, ctors, _) if n == name => Some((params.as_slice(), ctors.as_slice())),
        _ => None,
    })
}

/// The data type a constructor belongs to, and for each field the shared node that holds it: "" when
/// the field is held as it is, ZRec when it is of that data type itself, ZRef when the way back leads
/// through another data type. Either is released by a loop, so a long chain never recurses when it is
/// dropped.
fn constructor(c: &Checker, k: &str) -> Option<(String, Vec<&'static str>)> {
    constructor_in(c, k, false)
}
fn constructor_in(c: &Checker, k: &str, io: bool) -> Option<(String, Vec<&'static str>)> {
    c.unit.decls.iter().find_map(|d| match d {
        check::CDecl::Data(n, _, ctors, _) if data_in(c, n, io).is_some() => ctors.iter().find(|x| x.name == k).map(|x| {
            {
                let group = tangled(c, n);
                (n.clone(), x.fields.iter().map(|&f| node(c, f, n, group)).collect())
            }
        }),
        _ => None,
    })
}

/// Result's own constructors, which are Rust's: Ok and Err each hold one value. A program that
/// declares constructors of these names in a data type of its own keeps that type.
fn result(c: &Checker, k: &str) -> bool {
    c.unit.decls.iter().any(|d| {
        matches!(d, check::CDecl::Data(n, _, ctors, _) if n == "Result" && ctors.iter().any(|x| x.name == k && x.fields.len() == 1))
    })
}

/// Whether a value of the written type holds one of the data type: such a field is a shared node, since
/// Rattle refuses a type that contains itself even through another data type's argument (Rose a holding
/// List (Rose a)). A function, an Io and a collection already hold theirs behind a pointer.
fn mentions(c: &Checker, t: usize, name: &str) -> bool {
    let mut names = vec![];
    held(c, t, &mut names);
    names.iter().any(|n| *n == name)
}

/// The data types a written type names, but for those only reached through a pointer.
fn held<'c>(c: &'c Checker, t: usize, names: &mut Vec<&'c str>) {
    let mut args = vec![];
    let mut h = t;
    while let TySyn::App(f, a) = c.unit.src.types[h].0 {
        args.push(a);
        h = f;
    }
    let TySyn::Con(k) = &c.unit.src.types[h].0 else { return };
    if !c.unit.decls.iter().any(|d| matches!(d, check::CDecl::Data(n, ..) if n == k)) {
        return;
    }
    names.push(k);
    for a in args {
        held(c, a, names);
    }
}

/// Whether a value of one of the written types holds one of the data type `name` inside another data
/// type (Ty holding Form, whose fields are Ty).
fn returns(c: &Checker, from: &[usize], name: &str) -> bool {
    let mut names = vec![];
    from.iter().for_each(|&t| held(c, t, &mut names));
    let mut next = 0;
    while next < names.len() {
        let at = names[next];
        next += 1;
        if at == name || names[..next - 1].contains(&at) {
            continue;
        }
        for d in &c.unit.decls {
            let check::CDecl::Data(n, _, ctors, _) = d else { continue };
            if n != at {
                continue;
            }
            for &f in ctors.iter().flat_map(|k| &k.fields) {
                if mentions(c, f, name) {
                    return true;
                }
                held(c, f, &mut names);
            }
        }
    }
    false
}

/// Whether a data type and another contain each other.
fn tangled(c: &Checker, name: &str) -> bool {
    c.unit.decls.iter().any(|d| match d {
        check::CDecl::Data(n, _, ctors, _) if n == name => {
            returns(c, &ctors.iter().flat_map(|k| k.fields.iter().copied()).collect::<Vec<_>>(), name)
        }
        _ => false,
    })
}

/// The shared node a field of the data type `owner` is held in, if any; `group` says whether owner and
/// another data type contain each other.
fn node(c: &Checker, field: usize, owner: &str, group: bool) -> &'static str {
    if group {
        if mentions(c, field, owner) || returns(c, &[field], owner) { "ZRef" } else { "" }
    } else if mentions(c, field, owner) {
        "ZRec"
    } else {
        ""
    }
}

/// The constructor name at the head of a written type, after its arguments.
fn head(c: &Checker, mut t: usize) -> Option<&str> {
    let types = &c.unit.src.types;
    while let TySyn::App(a, _) = types[t].0 {
        t = a;
    }
    match &types[t].0 {
        TySyn::Con(k) => Some(k.as_str()),
        _ => None,
    }
}

/// Shared nodes for fields of a data type's own type, released by a loop; a node still shared elsewhere
/// stops the release there and costs one count. A node hands over only the children nobody else holds: the
/// first is released next, the others wait on a stack, so a list is released without allocating.
const NODES: &str = r#"pub trait ZTail { fn tails(&mut self, next: &mut Option<std::sync::Arc<Self>>, rest: &mut Vec<std::sync::Arc<Self>>); }
pub struct ZRec<T: ZTail>(Option<std::sync::Arc<T>>);
impl<T: ZTail> ZRec<T> { fn new(x: T) -> ZRec<T> { ZRec(Some(std::sync::Arc::new(x))) } }
impl<T: ZTail> ZRec<T> {
    fn hand(&mut self, next: &mut Option<std::sync::Arc<T>>, rest: &mut Vec<std::sync::Arc<T>>) {
        if let Some(a) = self.0.take() {
            if std::sync::Arc::strong_count(&a) == 1 { if next.is_none() { *next = Some(a); } else { rest.push(a); } }
        }
    }
}
impl<T: ZTail> ZRec<T> { fn see(&self) -> &T { match &self.0 { Some(a) => &**a, None => panic!("released node") } } }
impl<T: ZTail + Clone> ZRec<T> { fn get(&self) -> T { match &self.0 { Some(a) => (**a).clone(), None => panic!("released node") } } }
impl<T: ZTail + Clone> ZRec<T> { fn take(mut self) -> T { match self.0.take() { Some(a) => match std::sync::Arc::try_unwrap(a) { Ok(x) => x, Err(a) => (*a).clone() }, None => panic!("released node") } } }
impl<T: ZTail> Clone for ZRec<T> { fn clone(&self) -> ZRec<T> { ZRec(self.0.clone()) } }
impl<T, E> ZTail for Result<T, E> { fn tails(&mut self, _next: &mut Option<std::sync::Arc<Self>>, _rest: &mut Vec<std::sync::Arc<Self>>) {} }
impl<T: ZTail> Drop for ZRec<T> {
    fn drop(&mut self) {
        if let Some(a) = self.0.take() {
            if let Ok(mut node) = std::sync::Arc::try_unwrap(a) {
                let mut next = None;
                let mut rest = Vec::new();
                node.tails(&mut next, &mut rest);
                while let Some(a) = next.take().or_else(|| rest.pop()) {
                    if let Ok(mut node) = std::sync::Arc::try_unwrap(a) { node.tails(&mut next, &mut rest); }
                }
            }
        }
    }
}
"#;

/// Shared nodes between data types that contain each other. One loop releases nodes of any type: a node
/// nobody else holds hands over the nodes inside it before it goes. Added only to a program with such
/// data types.
const LINKS: &str = r#"pub trait ZGroup: 'static { fn links(&mut self, _out: &mut Vec<std::sync::Arc<dyn ZGroup>>) {} }
pub struct ZRef<T>(Option<std::sync::Arc<T>>, fn(std::sync::Arc<T>) -> std::sync::Arc<dyn ZGroup>);
fn zgroup<T: ZGroup>(a: std::sync::Arc<T>) -> std::sync::Arc<dyn ZGroup> { a }
impl<T: ZGroup> ZRef<T> { fn new(x: T) -> ZRef<T> { ZRef(Some(std::sync::Arc::new(x)), zgroup::<T>) } }
impl<T> ZRef<T> { fn see(&self) -> &T { match &self.0 { Some(a) => &**a, None => panic!("released node") } } }
impl<T: Clone> ZRef<T> { fn get(&self) -> T { match &self.0 { Some(a) => (**a).clone(), None => panic!("released node") } } }
impl<T: Clone> ZRef<T> { fn take(mut self) -> T { match self.0.take() { Some(a) => match std::sync::Arc::try_unwrap(a) { Ok(x) => x, Err(a) => (*a).clone() }, None => panic!("released node") } } }
impl<T> Clone for ZRef<T> { fn clone(&self) -> ZRef<T> { ZRef(self.0.clone(), self.1) } }
impl<T> Drop for ZRef<T> {
    fn drop(&mut self) {
        if let Some(a) = self.0.take() {
            if std::sync::Arc::strong_count(&a) == 1 {
                let mut a = (self.1)(a);
                let mut stack = Vec::new();
                if let Some(node) = std::sync::Arc::get_mut(&mut a) { node.links(&mut stack); }
                while let Some(mut a) = stack.pop() { if let Some(node) = std::sync::Arc::get_mut(&mut a) { node.links(&mut stack); } }
            }
        }
    }
}
impl ZGroup for () {} impl ZGroup for bool {} impl ZGroup for usize {} impl ZGroup for String {}
impl ZGroup for u8 {} impl ZGroup for u32 {} impl ZGroup for u64 {} impl ZGroup for i64 {}
impl<T: 'static> ZGroup for Vec<T> {}
impl ZGroup for std::sync::Arc<Vec<u8>> {}
impl<A: 'static, B: 'static> ZGroup for std::sync::Arc<dyn Fn(A) -> B + Send + Sync> {}
impl<T: ZGroup, E: ZGroup> ZGroup for Result<T, E> { fn links(&mut self, out: &mut Vec<std::sync::Arc<dyn ZGroup>>) { match self { Ok(x) => x.links(out), Err(x) => x.links(out) } } }
"#;

/// Patterns that move the owner out of a uniquely owned wrapper. Follow constructor
/// parameters through sums such as Option (Result Text Chain), stopping at the
/// owner. A recursive container (e.g. List) has its own shared links.
fn wrapped(c: &Checker, t: usize, owner: &str, io: bool) -> Vec<String> {
    let Some(name) = head(c, t) else { return vec![] };
    if name == owner {
        return vec![String::from("child")];
    }
    let mut args = Vec::new();
    let mut h = t;
    while let TySyn::App(a, b) = c.unit.src.types[h].0 {
        args.push(b);
        h = a;
    }
    args.reverse();
    let mut patterns = Vec::new();
    for d in &c.unit.decls {
        let check::CDecl::Data(n, params, ctors, _) = d else { continue };
        if n != name || params.len() != args.len() {
            continue;
        }
        for k in ctors {
            if k.fields.len() != 1 {
                continue;
            }
            let TySyn::Var(v) = &c.unit.src.types[k.fields[0]].0 else { continue };
            let Some(i) = params.iter().position(|p| p == v) else { continue };
            let prefix = if !io && name == "Result" { String::new() } else { format!("D_{name}::") };
            for inner in wrapped(c, args[i], owner, io) {
                patterns.push(format!("{prefix}{}({inner})", k.name));
            }
        }
    }
    patterns
}

/// Whether the enum of this data type gets a release of its own (see `enums`): such a value is never taken apart.
fn releases(c: &Checker, name: &str) -> bool {
    let group = tangled(c, name);
    c.unit.decls.iter().any(|d| matches!(d, check::CDecl::Data(n, _, ctors, _) if n == name && ctors.iter().any(|k| {
        k.fields.iter().any(|&f| node(c, f, name, group) != "ZRef" && mentions(c, f, name)
            && head(c, f) != Some(name) && !wrapped(c, f, name, false).is_empty())
    })))
}

/// Whether any two data types of the program contain each other.
fn links(c: &Checker) -> bool {
    c.unit.decls.iter().any(|d| matches!(d, check::CDecl::Data(n, ..) if tangled(c, n)))
}

/// The enums of every lowerable data type; a type whose fields cannot be lowered is left out,
/// and a constructor of it is refused where it is used.
fn enums(c: &Checker, io: bool, library: bool) -> String {
    let mut out = String::from(NODES);
    let linked = links(c);
    if linked {
        out.push_str(LINKS);
        if io {
            out.push_str("impl<A: 'static> ZGroup for D_Io<A> {}\nimpl<A: 'static> ZGroup for D_Fiber<A> {}\n");
        }
        if library {
            out.push_str("impl<A: 'static> ZGroup for zstd::Array<A> {}\nimpl<A: 'static> ZGroup for zstd::Set<A> {}\nimpl<A: 'static, B: 'static> ZGroup for zstd::Map<A, B> {}\n");
        }
    }
    let field = |f: usize, params: &[String]| if io { io::ty(c, f, &[]) } else { render(c, f, false, params).map(|x| x.1) };
    for d in &c.unit.decls {
        let check::CDecl::Data(name, params, ctors, _) = d else { continue };
        if data_in(c, name, io).is_none() {
            continue;
        }
        let vars: Vec<String> = params.iter().map(|p| format!("T_{p}")).collect();
        let generics = if vars.is_empty() { String::new() } else { format!("<{}>", vars.join(", ")) };
        let ty = format!("D_{name}{generics}");
        let mut variants = vec![];
        let mut tails = vec![];
        let mut drains = Vec::new();
        let mut indirect = false;
        let mut opened = String::new();
        let group = linked && tangled(c, name);
        let mut ok = true;
        for k in ctors {
            let mut fields = vec![];
            let mut own = vec![];
            let mut bindings = Vec::new();
            let mut drain = String::new();
            let nodes: Vec<&str> = k.fields.iter().map(|&f| node(c, f, name, group)).collect();
            if linked && !nodes.is_empty() {
                let each: Vec<String> = (0..nodes.len()).map(|j| format!("f{j}")).collect();
                let hand: String = nodes.iter().enumerate().map(|(j, held)| match *held {
                    "" => format!("f{j}.links(out); "),
                    _ => format!("if let Some(a) = f{j}.0.take() {{ if std::sync::Arc::strong_count(&a) == 1 {{ out.push(a); }} }} "),
                }).collect();
                opened.push_str(&format!("D_{name}::{}({}) => {{ {hand}}} ", k.name, each.join(", ")));
            }
            for (j, &f) in k.fields.iter().enumerate() {
                if nodes[j] == "ZRef" {
                    bindings.push(String::from("_"));
                    match field(f, params) {
                        Ok(r) => fields.push(format!("ZRef<{r}>")),
                        Err(_) => ok = false,
                    }
                    continue;
                }
                let paths = if mentions(c, f, name) { wrapped(c, f, name, io) } else { vec![] };
                if paths.is_empty() {
                    bindings.push(String::from("_"));
                } else {
                    bindings.push(format!("f{j}"));
                    indirect |= head(c, f) != Some(name.as_str());
                    drain.push_str(&format!("if let Some(a) = f{j}.0.take() {{ if let Ok(value) = std::sync::Arc::try_unwrap(a) {{ match value {{ "));
                    for path in paths {
                        drain.push_str(&format!("{path} => stack.push(child), "));
                    }
                    drain.push_str("_ => {} } } } ");
                }
                if head(c, f) == Some(name.as_str()) {
                    fields.push(format!("ZRec<{ty}>"));
                    own.push(j);
                } else if mentions(c, f, name) {
                    match field(f, params) {
                        Ok(r) => fields.push(format!("ZRec<{r}>")),
                        Err(_) => ok = false,
                    }
                } else {
                    match field(f, params) {
                        Ok(r) => fields.push(r),
                        Err(_) => ok = false,
                    }
                }
            }
            variants.push(if fields.is_empty() { k.name.clone() } else { format!("{}({})", k.name, fields.join(", ")) });
            if !drain.is_empty() {
                drains.push(format!("D_{name}::{}({}) => {{ {drain} }} ", k.name, bindings.join(", ")));
            }
            if !own.is_empty() {
                let names: Vec<String> = (0..k.fields.len()).map(|j| if own.contains(&j) { format!("f{j}") } else { "_".into() }).collect();
                let takes: String = own.iter().map(|j| format!("f{j}.hand(next, rest); ")).collect();
                tails.push(format!("D_{name}::{}({}) => {{ {takes}}} ", k.name, names.join(", ")));
            }
        }
        if !ok {
            continue;
        }
        out.push_str(&format!("#[derive(Clone)] pub enum {ty} {{ {} }}\n", variants.join(", ")));
        out.push_str(&format!(
            "impl{generics} ZTail for {ty} {{ fn tails(&mut self, next: &mut Option<std::sync::Arc<Self>>, rest: &mut Vec<std::sync::Arc<Self>>) {{ match self {{ {}_ => {{}} }} }} }}\n",
            tails.concat()
        ));
        if linked {
            let bounds: Vec<String> = vars.iter().map(|v| format!("{v}: ZGroup")).collect();
            let bounds = if vars.is_empty() { String::new() } else { format!("<{}>", bounds.join(", ")) };
            out.push_str(&format!("impl{bounds} ZGroup for {ty} {{ fn links(&mut self, out: &mut Vec<std::sync::Arc<dyn ZGroup>>) {{ match self {{ {opened}_ => {{}} }} }} }}\n"));
        }
        // Wrapped fields have different Arc types. Collect their payloads on one
        // stack of owner values. Each popped value drops with its links emptied.
        if indirect {
            out.push_str(&format!(
                "impl{generics} {ty} {{ fn drain_links(&mut self, stack: &mut Vec<Self>) {{ match self {{ {}_ => {{}} }} }} }}\n",
                drains.concat()
            ));
            out.push_str(&format!(
                "impl{generics} Drop for {ty} {{ fn drop(&mut self) {{ let mut stack = Vec::new(); self.drain_links(&mut stack); while let Some(mut node) = stack.pop() {{ node.drain_links(&mut stack); }} }} }}\n"
            ));
        }
    }
    out
}

/// A constructor over values written as "x, y, ...", each put in its shared node where it has one.
fn fields(path: &str, values: &str, own: &[&str]) -> String {
    let held: Vec<String> = values.split(", ").zip(own).map(|(v, own)| if own.is_empty() { v.to_string() } else { format!("{own}::new({v})") }).collect();
    format!("{path}({})", held.join(", "))
}

/// The reads of a local that are its last on every path, so they move the value instead of copying it.
/// Walked in reverse evaluation order; the arms of an if or a match are separate paths, so a local
/// can be moved in each arm. Lambda bodies run later and maybe often: they keep their captures.
struct Moves(std::collections::HashSet<usize>);
impl Moves {
    fn contains(&self, n: usize) -> bool {
        self.0.contains(&n)
    }
}
fn last_uses(c: &Checker, f: &Function) -> Moves {
    use std::collections::HashSet;
    fn walk(c: &Checker, f: &Function, n: usize, live: &mut HashSet<usize>, out: &mut HashSet<usize>) {
        match &c.unit.core[n].0 {
            C::Var(_) => {
                if let Some(Ref::Local(s)) = f.body.refs.get(&n) {
                    if live.insert(*s) {
                        out.insert(n);
                    }
                }
            }
            C::Lam(..) => live.extend(f.body.captures[&n].iter().copied()),
            C::If(a, b, d) => {
                let mut other = live.clone();
                walk(c, f, *b, live, out);
                walk(c, f, *d, &mut other, out);
                live.extend(other);
                walk(c, f, *a, live, out);
            }
            C::Seq(a, b) | C::Let(_, a, b) | C::Op(_, a, b) => {
                walk(c, f, *b, live, out);
                walk(c, f, *a, live, out);
            }
            C::App(h, args) => {
                for a in args.iter().rev() {
                    walk(c, f, *a, live, out);
                }
                walk(c, f, *h, live, out);
            }
            C::Match(s, arms) => {
                let after = live.clone();
                for (_, b) in arms {
                    let mut arm = after.clone();
                    walk(c, f, *b, &mut arm, out);
                    live.extend(arm);
                }
                walk(c, f, *s, live, out);
            }
            C::Nat(_) | C::Bool(_) | C::Text(_) | C::Unit | C::Con(_) => {}
        }
    }
    let (mut live, mut out) = (HashSet::new(), HashSet::new());
    walk(c, f, f.root, &mut live, &mut out);
    Moves(out)
}


// A borrowed slot may only feed a read or another borrowed slot. Work
// backwards from escapes, retaining cycles with no escaping use. Loop
// transitions also constrain the destination: its slice must come from
// outside the loop, never from an owner dropped at the end of this arm.
type Borrows = Vec<std::collections::HashSet<usize>>;

fn byte_reader(f: &Function, head: usize, count: usize) -> Option<&str> {
    if f.functions.contains_key(&head) { return None; }
    let Ref::Global(name) = f.body.refs.get(&head)? else { return None };
    match (name.as_str(), count) {
        ("bytesLength", 1) | ("bytesAt", 2) | ("bytesSlice", 3) => Some(name),
        _ => None,
    }
}

fn borrow_bytes(c: &Checker, graph: &[Function], edges: &[Vec<mutual::Edge>], groups: &[Vec<usize>]) -> Borrows {
    let mut slots: Borrows = vec![Default::default(); graph.len()];
    for (i, f) in graph.iter().enumerate() {
        let Target::Def(name) = &f.target else { continue };
        if f.body.params.is_empty() || peel(c, f).0.len() != f.body.params.len() { continue; }
        if let Ok((types, _)) = shape(c, name, f.body.params.len()) {
            for (&slot, ty) in f.body.params.iter().zip(types) {
                if ty == "std::sync::Arc<Vec<u8>>" { slots[i].insert(slot); }
            }
        }
    }
    if slots.iter().all(|set| set.is_empty()) { return slots; }
    // Partial calls produce closures with an owned calling convention.
    for f in graph {
        let mut todo = vec![f.root];
        while let Some(n) = todo.pop() {
            if let C::App(h, args) = &c.unit.core[n].0 {
                if let Some(&target) = f.functions.get(h) {
                    if args.len() == graph[target].body.params.len() {
                        todo.extend(args.iter().copied());
                        continue;
                    }
                }
            }
            if let Some(&target) = f.functions.get(&n) { slots[target].clear(); }
            todo.extend(parts(&c.unit.core[n].0));
        }
    }
    loop {
        let mut changed = false;
        for group in groups {
            for &i in group {
                let f = &graph[i];
                for edge in &edges[i] {
                    if !group.contains(&edge.target) { continue; }
                    for (arg, slot) in edge.site.arguments.iter().zip(&graph[edge.target].body.params) {
                        if !matches!(f.body.refs.get(arg), Some(Ref::Local(s)) if slots[i].contains(s)) {
                            changed |= slots[edge.target].remove(slot);
                        }
                    }
                }
                if slots[i].is_empty() { continue; }
                let mut todo = vec![f.root];
                while let Some(n) = todo.pop() {
                    match &c.unit.core[n].0 {
                        C::Var(_) => if let Some(Ref::Local(s)) = f.body.refs.get(&n) {
                            changed |= slots[i].remove(s);
                        },
                        C::Lam(..) => for slot in &f.body.captures[&n] {
                            changed |= slots[i].remove(slot);
                        },
                        C::App(h, args) => {
                            todo.push(*h);
                            for (j, &a) in args.iter().enumerate() {
                                if let Some(Ref::Local(_)) = f.body.refs.get(&a) {
                                    if j == 0 && byte_reader(f, *h, args.len()).is_some() { continue; }
                                    if let Some(&t) = f.functions.get(h) {
                                        if let Some(slot) = graph[t].body.params.get(j) {
                                            if slots[t].contains(slot) { continue; }
                                        }
                                    }
                                }
                                todo.push(a);
                            }
                        }
                        other => todo.extend(parts(other)),
                    }
                }
            }
        }
        if !changed { return slots; }
    }
}

// Nodes and texts a function only looks at are borrowed (T798), as bytes are above. A parameter is
// borrowed while every use of it is a look: the scrutinee of a match on a data type, an operand of ==,
// the length of a text, or an argument for a parameter that is itself borrowed. A loop hands a borrowed
// parameter only a part of what it borrowed, and so does a group of functions that call each other last.
// Anything else keeps the value, so the parameter stays owned.
// A field matched out of a value is a reference into it and is copied only where it is kept.
#[derive(Default, Clone)]
struct Looks {
    /// Parameters taken by reference.
    params: std::collections::HashSet<usize>,
    /// Every slot that holds a reference: those parameters, the fields matched out of a value, and the
    /// locals that only name one of these again.
    slots: std::collections::HashSet<usize>,
    /// Locals bound to another reference, with the borrowed parameter they name, if any.
    aliases: std::collections::HashMap<usize, Option<usize>>,
    /// Matches that take an owned value apart at its last use: its fields move out instead of being copied.
    takes: std::collections::HashSet<usize>,
    /// The reads that move their local: its last on every path, but for those that would move a value lent beside them.
    moves: std::collections::HashSet<usize>,
}

fn holds(ty: &str) -> bool {
    ty.starts_with("D_") || ty == "String"
}

/// A slot's Rattle type, read from a use of it.
fn slot_type(c: &Checker, views: &Views, f: &Function, slot: usize) -> Option<String> {
    let n = f.body.refs.iter().find_map(|(n, r)| matches!(r, Ref::Local(s) if *s == slot).then_some(*n))?;
    render_view(c, &view(c, views, n)?)
}

/// The data type a match takes apart, when it is a data type lowered as an enum.
fn user_match(c: &Checker, arms: &[(check::FlatPat, usize)]) -> bool {
    arms.iter().any(|(p, _)| matches!(p, check::FlatPat::Con(k, ..) if constructor(c, k).is_some()))
}

fn text_reader(f: &Function, head: usize, count: usize) -> bool {
    !f.functions.contains_key(&head) && count == 1 && matches!(f.body.refs.get(&head), Some(Ref::Global(k)) if k == "textByteLength")
}

/// The last uses of a function's locals, without those that come while a reference into the local waits: the arguments
/// of a call and the sides of == are worked out in order, so in g(&v, h(v)) the second reads a copy. `lent` holds the
/// parameters each function takes by reference. A field, or another name for it, refers into the value it came from.
fn free_moves(c: &Checker, f: &Function, lent: &[std::collections::HashSet<usize>], graph: &[Function], aliases: &std::collections::HashMap<usize, Option<usize>>) -> Moves {
    let core = &c.unit.core;
    let local = |n: usize| match (&core[n].0, f.body.refs.get(&n)) { (C::Var(_), Some(Ref::Local(s))) => Some(*s), _ => None };
    let mut moves = last_uses(c, f);
    let mut within = std::collections::HashMap::new();
    let mut beside: Vec<(usize, Vec<usize>)> = vec![];
    let mut todo = vec![f.root];
    while let Some(n) = todo.pop() {
        match &core[n].0 {
            C::Match(s, arms) if user_match(c, arms) => if let Some(x) = local(*s) {
                for y in f.body.arms[&n].iter().flatten().flatten() { within.insert(*y, x); }
            },
            C::Let(_, a, _) if aliases.contains_key(&f.body.binds[&n]) => if let Some(x) = local(*a) { within.insert(f.body.binds[&n], x); },
            C::App(h, args) => if let Some(&target) = f.functions.get(h) {
                for (j, p) in graph[target].body.params.iter().enumerate().take(args.len()) {
                    if lent[target].contains(p) { if let Some(s) = local(args[j]) { beside.push((s, args[j + 1..].to_vec())); } }
                }
            },
            C::Op(op, a, b) if op == "==" => if let Some(s) = local(*a) { beside.push((s, vec![*b])); },
            _ => {}
        }
        todo.extend(parts(&core[n].0));
    }
    for (s, mut todo) in beside {
        let mut into = std::collections::HashSet::from([s]);
        let mut at = s;
        while let Some(&x) = within.get(&at) { if !into.insert(x) { break; } at = x; }
        while let Some(n) = todo.pop() {
            if local(n).is_some_and(|x| into.contains(&x)) { moves.0.remove(&n); }
            todo.extend(parts(&core[n].0));
        }
    }
    moves
}

fn borrow_nodes(c: &Checker, views: &Views, graph: &[Function], edges: &[Vec<mutual::Edge>], groups: &[Vec<usize>], emitted: &[bool]) -> Vec<Looks> {
    let mut looks: Vec<Looks> = vec![Default::default(); graph.len()];
    let mut group = vec![usize::MAX; graph.len()];
    for (g, members) in groups.iter().enumerate() {
        if members.len() > 1 { for &i in members { group[i] = g; } }
    }
    for (i, f) in graph.iter().enumerate() {
        if !emitted[i] { continue; }
        // Fields matched out of a data value, for every match on one.
        let mut todo = vec![f.root];
        while let Some(n) = todo.pop() {
            let e = &c.unit.core[n].0;
            if let C::Match(_, arms) = e {
                if user_match(c, arms) {
                    for (k, (p, _)) in arms.iter().enumerate() {
                        if !matches!(p, check::FlatPat::Con(..)) { continue; }
                        for s in f.body.arms[&n][k].iter().flatten() {
                            if slot_type(c, views, f, *s).is_some_and(|t| holds(&t)) { looks[i].slots.insert(*s); }
                        }
                    }
                }
            }
            todo.extend(parts(e));
        }
        let Target::Def(name) = &f.target else { continue };
        if i == 0 || f.body.params.is_empty() || peel(c, f).0.len() != f.body.params.len() { continue; }
        if let Ok((types, _)) = shape(c, name, f.body.params.len()) {
            for (&slot, ty) in f.body.params.iter().zip(types) {
                if holds(&ty) { looks[i].params.insert(slot); }
            }
        }
    }
    // A function used as a value, or given only some arguments, is called with owned values.
    for f in graph {
        let mut todo = vec![f.root];
        while let Some(n) = todo.pop() {
            if let C::App(h, args) = &c.unit.core[n].0 {
                if let Some(&target) = f.functions.get(h) {
                    if args.len() == graph[target].body.params.len() {
                        todo.extend(args.iter().copied());
                        continue;
                    }
                }
            }
            if let Some(&target) = f.functions.get(&n) { looks[target].params.clear(); }
            todo.extend(parts(&c.unit.core[n].0));
        }
    }
    // Per function, the slots whose value goes on somewhere.
    let mut keeps = vec![std::collections::HashSet::new(); graph.len()];
    loop {
        let mut changed = false;
        for i in 0..graph.len() {
            if !emitted[i] { continue; }
            let f = &graph[i];
            let sites = tail::self_calls(&c.unit.core, graph, i);
            // Slots that refer into what a borrowed parameter refers to, and so outlive one round of a loop.
            let mut rooted: std::collections::HashSet<usize> = looks[i].params.clone();
            let mut kept = std::collections::HashSet::new();
            let mut aliases = std::collections::HashMap::new();
            let mut stored = std::collections::HashSet::new();
            let mut evicted = vec![];
            // A tail call inside the group becomes its next state, which outlives this function's own values.
            let jumps: Vec<&mutual::Edge> = edges[i].iter().filter(|e| group[i] != usize::MAX && group[e.target] == group[i]).collect();
            struct W<'a> { stored: &'a mut std::collections::HashSet<usize>, names: std::collections::HashMap<usize, usize>,
                evicted: &'a mut Vec<(usize, usize)>, jumps: &'a [&'a mutual::Edge], c: &'a Checker, f: &'a Function, graph: &'a [Function], looks: &'a [Looks], i: usize,
                sites: &'a [tail::TailCall], rooted: &'a mut std::collections::HashSet<usize>, kept: &'a mut std::collections::HashSet<usize>,
                aliases: &'a mut std::collections::HashMap<usize, Option<usize>>, lambda: usize }
            impl W<'_> {
                fn local(&self, n: usize) -> Option<usize> {
                    match (&self.c.unit.core[n].0, self.f.body.refs.get(&n)) { (C::Var(_), Some(Ref::Local(s))) => Some(*s), _ => None }
                }
                /// What keeping a slot keeps: the borrowed parameter it names, or itself.
                fn keep(&mut self, s: usize) {
                    let root = self.aliases.get(&s).copied().flatten().unwrap_or(s);
                    self.kept.insert(root);
                    let mut named = Some(s);
                    while let Some(s) = named { self.stored.insert(s); named = self.names.get(&s).copied(); }
                }
                fn is_ref(&self, s: usize) -> bool {
                    self.looks[self.i].params.contains(&s) || self.looks[self.i].slots.contains(&s) || self.aliases.contains_key(&s)
                }
                fn walk(&mut self, n: usize, look: bool) {
                    let (c, f) = (self.c, self.f);
                    match &c.unit.core[n].0 {
                        C::Var(_) => if let Some(s) = self.local(n) { if !look { self.keep(s); } },
                        C::Lam(_, body) => {
                            for &s in &f.body.captures[&n] { self.keep(s); }
                            self.lambda += 1; self.walk(*body, false); self.lambda -= 1;
                        }
                        C::Let(_, a, b) if self.lambda == 0 && self.local(*a).is_some_and(|x| self.is_ref(x)) => {
                            let x = self.local(*a).unwrap();
                            let y = f.body.binds[&n];
                            let root = if self.looks[self.i].params.contains(&x) { Some(x) } else { self.aliases.get(&x).copied().flatten() };
                            self.aliases.insert(y, root);
                            self.names.insert(y, x);
                            if self.rooted.contains(&x) { self.rooted.insert(y); }
                            self.walk(*b, false);
                        }
                        C::Match(s, arms) => {
                            let user = user_match(c, arms);
                            if user {
                                if let Some(x) = self.local(*s) {
                                    if self.rooted.contains(&x) {
                                        for (k, (p, _)) in arms.iter().enumerate() {
                                            if !matches!(p, check::FlatPat::Con(..)) { continue; }
                                            for a in f.body.arms[&n][k].iter().flatten() {
                                                if self.looks[self.i].slots.contains(a) { self.rooted.insert(*a); }
                                            }
                                        }
                                    }
                                }
                            }
                            self.walk(*s, user);
                            for (_, b) in arms { self.walk(*b, false); }
                        }
                        C::Op(op, a, b) => { let eq = op == "=="; self.walk(*a, eq); self.walk(*b, eq || op == "++"); }
                        C::App(h, args) => {
                            if let Some(e) = self.jumps.iter().copied().find(|e| e.site.node == n) {
                                for (j, &a) in e.site.arguments.iter().enumerate() {
                                    let p = self.graph[e.target].body.params[j];
                                    let lent = self.looks[e.target].params.contains(&p);
                                    let ok = lent && self.local(a).is_some_and(|s| self.rooted.contains(&s));
                                    if lent && !ok { self.evicted.push((e.target, p)); }
                                    self.walk(a, ok);
                                }
                                return;
                            }
                            if let Some(site) = self.sites.iter().find(|s| s.node == n) {
                                for (j, &a) in site.arguments.iter().enumerate() {
                                    let p = f.body.params[j];
                                    let ok = self.looks[self.i].params.contains(&p)
                                        && self.local(a).is_some_and(|s| self.rooted.contains(&s));
                                    if self.looks[self.i].params.contains(&p) && !ok { self.kept.insert(p); }
                                    self.walk(a, ok);
                                }
                                return;
                            }
                            let target = f.functions.get(h).copied();
                            for (j, &a) in args.iter().enumerate() {
                                let look = match target {
                                    Some(t) => self.graph[t].body.params.get(j).is_some_and(|p| self.looks[t].params.contains(p)),
                                    None => text_reader(f, *h, args.len()),
                                };
                                self.walk(a, look);
                            }
                            self.walk(*h, false);
                        }
                        other => for p in parts(other) { self.walk(p, false); },
                    }
                }
            }
            // Arms are walked after their scrutinee, so a field is known as rooted before its uses.
            W { stored: &mut stored, names: Default::default(), evicted: &mut evicted, jumps: &jumps, c, f, graph, looks: &looks, i, sites: &sites, rooted: &mut rooted, kept: &mut kept, aliases: &mut aliases, lambda: 0 }.walk(f.root, false);
            for p in kept {
                changed |= looks[i].params.remove(&p);
            }
            for (target, p) in evicted { changed |= looks[target].params.remove(&p); }
            looks[i].aliases = aliases;
            keeps[i] = stored;
        }
        if !changed { break; }
    }
    let lent: Vec<_> = looks.iter().map(|l| l.params.clone()).collect();
    for (i, f) in graph.iter().enumerate() {
        if emitted[i] {
            let moves = free_moves(c, f, &lent, graph, &looks[i].aliases);
            take_apart(c, f, &mut looks[i], &mut keeps[i], &moves);
            looks[i].moves = moves.0;
        }
    }
    for l in &mut looks {
        let params = l.params.clone();
        l.slots.extend(params);
        let aliases: Vec<usize> = l.aliases.keys().copied().collect();
        l.slots.extend(aliases);
    }
    looks
}

/// Finds the matches on an owned value, at its last use, that keep some field: there the fields move out of the
/// value and are owned from then on. Outer matches come first, since a field of a borrowed value stays borrowed.
fn take_apart(c: &Checker, f: &Function, l: &mut Looks, stored: &mut std::collections::HashSet<usize>, moves: &Moves) {
    let local = |n: usize| match (&c.unit.core[n].0, f.body.refs.get(&n)) { (C::Var(_), Some(Ref::Local(s))) => Some(*s), _ => None };
    let mut matches = vec![];
    let mut todo = vec![f.root];
    while let Some(n) = todo.pop() {
        if let C::Match(s, arms) = &c.unit.core[n].0 {
            if user_match(c, arms) { matches.push((n, *s)); }
        }
        todo.extend(parts(&c.unit.core[n].0));
    }
    // A value whose field is kept is wanted whole, so that the value it stands in is taken apart too.
    loop {
        let before = stored.len();
        for &(n, s) in &matches {
            if f.body.arms[&n].iter().flatten().flatten().any(|x| stored.contains(x)) {
                if let Some(x) = local(s).filter(|_| moves.contains(s)) { stored.insert(x); }
            }
        }
        if stored.len() == before { break; }
    }
    let mut todo = vec![(f.root, false)];
    while let Some((n, inside)) = todo.pop() {
        let e = &c.unit.core[n].0;
        let is_ref = |l: &Looks, s: usize| l.params.contains(&s) || l.slots.contains(&s) || l.aliases.contains_key(&s);
        match e {
            C::Let(_, a, _) => {
                let y = f.body.binds[&n];
                if l.aliases.contains_key(&y) && !local(*a).is_some_and(|x| is_ref(l, x)) { l.aliases.remove(&y); }
            }
            C::Match(s, arms) if user_match(c, arms) => {
                let owned = match local(*s) {
                    Some(x) => !inside && !is_ref(l, x) && moves.contains(*s),
                    None => true,
                };
                let fields: Vec<usize> = f.body.arms[&n].iter().flatten().flatten().copied().collect();
                let data = arms.iter().find_map(|(p, _)| match p { check::FlatPat::Con(k, ..) => constructor(c, k), _ => None });
                if owned && fields.iter().any(|x| stored.contains(x)) && data.is_some_and(|(d, _)| !releases(c, &d)) {
                    for x in fields { l.slots.remove(&x); }
                    l.takes.insert(n);
                }
            }
            _ => {}
        }
        let inner = inside || matches!(e, C::Lam(..));
        // What is bound or matched is looked at before the code that uses its parts.
        let mut next = parts(e);
        next.reverse();
        todo.extend(next.into_iter().map(|m| (m, inner)));
    }
}

struct Emit<'a> {
    borrowed: &'a Borrows,
    looks: &'a [Looks],
    /// Slots a closure holds its own copy of while its body is written.
    owned_here: std::cell::RefCell<std::collections::HashSet<usize>>,
    checker: &'a Checker,
    views: &'a Views,
    plan: fusion::Plan,
    graph: &'a [Function],
    owner: usize,
    moves: Moves,
    sites: Vec<tail::TailCall>,
    /// Tail calls to another member of the same group: the number of the group's loop and the call.
    jumps: Vec<(usize, &'a mutual::Edge)>,
    /// Parameters of an applied lambda that were given a lambda: the slot stands for that lambda,
    /// so each call of it is applied in place and Rust types every use apart.
    given: std::cell::RefCell<std::collections::HashMap<usize, usize>>,
}
impl Emit<'_> {
    /// Whether a slot holds a reference here (a closure body holds its own copies).
    fn is_ref(&self, s: usize) -> bool {
        self.looks[self.owner].slots.contains(&s) && !self.owned_here.borrow().contains(&s)
    }
    /// The slot a node reads, when it is a local that is not a lambda.
    fn local(&self, n: usize) -> Option<usize> {
        match (&self.checker.unit.core[n].0, self.graph[self.owner].body.refs.get(&n)) {
            (C::Var(_), Some(Ref::Local(s))) if self.lambda_of(n).is_none() => Some(*s),
            _ => None,
        }
    }
    /// A reference to a value for a parameter that only looks at it.
    fn look(&self, n: usize) -> R<String> {
        if let C::Text(t) = &self.checker.unit.core[n].0 { return Ok(format!("{t:?}")); }
        Ok(match self.local(n) {
            Some(s) if self.is_ref(s) => format!("v{s}"),
            Some(s) => format!("&v{s}"),
            None => format!("&({})", self.expr(n)?),
        })
    }
    /// A body written with these slots held as owned copies, as a closure holds them.
    fn owning<T>(&self, slots: &[usize], write: impl FnOnce() -> T) -> T {
        let added: Vec<usize> = slots.iter().copied().filter(|s| self.owned_here.borrow_mut().insert(*s)).collect();
        let out = write();
        for s in added { self.owned_here.borrow_mut().remove(&s); }
        out
    }
    /// The lambda a node stands for: a lambda itself, or a local given one by an applied lambda.
    fn lambda_of(&self, n: usize) -> Option<usize> {
        match &self.checker.unit.core[n].0 {
            C::Lam(..) => Some(n),
            C::Var(_) => match self.graph[self.owner].body.refs.get(&n) {
                Some(Ref::Local(slot)) => self.given.borrow().get(slot).copied(),
                _ => None,
            },
            _ => None,
        }
    }
    /// A lambda applied to all its arguments where it stands (each use of a generalised local
    /// function is its own copy after checking): a lambda argument is substituted, any other is
    /// bound in order, then the body follows.
    fn apply(&self, lam: usize, args: &[usize]) -> R<String> {
        let f = &self.graph[self.owner];
        let core = &self.checker.unit.core;
        let mut code = String::from("{ ");
        let mut node = lam;
        let mut saved = vec![];
        for &a in args {
            let C::Lam(_, body) = &core[node].0 else {
                fail!("a lambda given more arguments than it takes")
            };
            let slot = f.body.binds[&node];
            match self.lambda_of(a) {
                Some(l) => {
                    let old = self.given.borrow_mut().insert(slot, l);
                    saved.push((slot, old));
                }
                None => code.push_str(&format!("let v{slot} = {}; ", self.expr(a)?)),
            }
            node = *body;
        }
        ensure!(!matches!(core[node].0, C::Lam(..)), "a lambda given fewer arguments than it takes");
        let body = self.expr(node);
        let mut given = self.given.borrow_mut();
        for (slot, old) in saved.into_iter().rev() {
            match old {
                Some(o) => given.insert(slot, o),
                None => given.remove(&slot),
            };
        }
        Ok(code + &body? + " }")
    }
    fn expr(&self, n: usize) -> R<String> {
        let f = &self.graph[self.owner];
        let emit = |i: &usize| self.expr(*i);
        if let Some((id, edge)) = self.jumps.iter().find(|(_, e)| e.site.node == n) {
            return mutual::jump(*id, edge, |j, i| {
                let p = self.graph[edge.target].body.params[j];
                if self.looks[edge.target].params.contains(&p) { self.look(*i) } else { emit(i) }
            });
        }
        if let Some(site) = self.sites.iter().find(|s| s.node == n) {
            let mut code = String::from("{\n");
            // The old frame remains visible even to the last argument.
            for (i, arg) in site.arguments.iter().enumerate() {
                let value = if self.looks[self.owner].params.contains(&f.body.params[i]) { self.look(*arg)? } else { emit(arg)? };
                code.push_str(&format!("let next{i} = {value};\n"));
            }
            for (i, slot) in f.body.params.iter().enumerate() {
                code.push_str(&format!("v{slot} = next{i};\n"));
            }
            code.push_str("continue; }");
            return Ok(code);
        }
        Ok(match &self.checker.unit.core[n].0 {
            C::Con(k) if lists::shapes(self.checker).any(|(_, nil, _)| nil == k) => {
                format!("Vec::<{UNARY}>::new()")
            }
            C::Nat(k) => format!("{k}usize"),
            C::Text(t) => format!("String::from({t:?})"),
            C::Unit => "()".into(),
            C::Bool(b) => b.to_string(),
            C::Var(_) if self.lambda_of(n).is_some() => self.expr(self.lambda_of(n).unwrap())?,
            C::Var(_) => match &f.body.refs[&n] {
                Ref::Local(slot) if self.is_ref(*slot) => format!("v{slot}.clone()"),
                Ref::Local(slot) if self.borrowed[self.owner].contains(slot) || self.moves.contains(n) => format!("v{slot}"),
                Ref::Local(slot) => format!("v{slot}.clone()"),
                Ref::Global(_) => {
                    if let Some(&target) = f.functions.get(&n) {
                        if self.graph[target].body.params.len() == 1 {
                            let Target::Def(name) = &self.graph[target].target else {
                                fail!("a method used as a value")
                            };
                            let (inputs, effect, ret, _) = signature(self.checker, name)?;
                            if inputs == ["usize"] && !effect && ret == "usize" {
                                return Ok(closure(&[], "x", format!("g{target}(x)")));
                            }
                        }
                    } else if let Ref::Global(name) = &f.body.refs[&n] {
                        if let Some(count) = primitive_arity(name).filter(|&k| k > 0) {
                            let (args, ret) = self.settled(n, count, name)?;
                            return Ok(curry(&[], &args, &ret, "std::sync::Arc", |values| match name.as_str() {
                                "showNat" => format!("format!(\"{{}}\", {values})"),
                                _ => library_call(name, count, &values).unwrap(),
                            }));
                        }
                    }
                    self.call(n, &[])?
                }
            },
            C::Lam(..) if f.body.captures[&n].iter().any(|s| self.given.borrow().contains_key(s)) => {
                fail!("a closure over a function given to a local function")
            }
            C::Lam(_, body) => {
                let slot = f.body.binds[&n];
                let written = match view(self.checker, self.views, n) {
                    Some(View::Fun(a, b, _)) => render_view(self.checker, &a).zip(render_view(self.checker, &b)),
                    _ => None,
                };
                match written {
                    Some((x, y)) if (x.as_str(), y.as_str()) != ("usize", "usize") => {
                        let keep: String = f.body.captures[&n].iter().map(|s| format!("let v{s} = v{s}.clone(); ")).collect();
                        let ty = arrow(&[x.clone()], &y, "std::sync::Arc");
                        let inner = self.owning(&f.body.captures[&n], || emit(body))?;
                        format!("{{ {keep}let fun: {ty} = std::sync::Arc::new(move |v{slot}: {x}| -> {y} {{ {inner} }}); fun }}")
                    }
                    _ => closure(&f.body.captures[&n], &format!("v{slot}"), self.owning(&f.body.captures[&n], || emit(body))?),
                }
            }
            C::If(c, y, z) => format!("if {} {{ {} }} else {{ {} }}", emit(c)?, emit(y)?, emit(z)?),
            C::Seq(a, b) => format!("{{ {}; {} }}", emit(a)?, emit(b)?),
            C::Let(_, a, b) if self.is_ref(f.body.binds[&n]) => {
                format!("{{ let v{} = {}; {} }}", f.body.binds[&n], self.look(*a)?, emit(b)?)
            }
            C::Let(_, a, b) => {
                format!("{{ let v{} = {}; {} }}", f.body.binds[&n], emit(a)?, emit(b)?)
            }
            C::Op(op, a, b) => {
                if op == "++" {
                    // Move a last-use left operand into the accumulator. Append each
                    // remaining piece before evaluating the next, so a later use
                    // may move a value we just read. Never retain a view in a node.
                    let mut pieces = vec![n];
                    let mut code = String::from("{ ");
                    let mut first = true;
                    while let Some(i) = pieces.pop() {
                        if let C::Op(join, l, r) = &self.checker.unit.core[i].0 {
                            if join == "++" { pieces.extend([*r, *l]); continue; }
                        }
                        if first {
                            code.push_str(&format!("let mut zl: String = {}; ", self.expr(i)?));
                            first = false;
                        } else {
                            code.push_str(&format!("{{ let zr: &str = {}; zl.push_str(&zr); }} ", self.look(i)?));
                        }
                    }
                    return Ok(code + "zl }");
                }
                if op == "==" && (matches!(self.checker.unit.core[*a].0, C::Text(_))
                    || matches!(self.checker.unit.core[*b].0, C::Text(_))
                    || matches!(view(self.checker, self.views, *a), Some(View::Con(k)) if k == "Text")) {
                    return Ok(format!("({} == {})", self.look(*a)?, self.look(*b)?));
                }
                // Equality only looks: a local is compared where it is, never copied first.
                let side = |i: &usize| -> R<String> {
                    match self.local(*i) {
                        Some(s) if op == "==" && self.is_ref(s) => Ok(format!("(*v{s})")),
                        Some(s) if op == "==" => Ok(format!("v{s}")),
                        _ => emit(i),
                    }
                };
                let (x, y) = (side(a)?, side(b)?);
                match op.as_str() {
                    "-" => format!("({x}).saturating_sub({y})"),
                    "+" | "*" | "<" | "==" => format!("({x} {op} {y})"),
                    _ => fail!("the operator {op}"),
                }
            }
            C::Match(scrut, arms) => {
                // The head is the newest element. Pop exactly once and bind the remaining vector as the tail.
                for (_, nil, cons) in lists::shapes(self.checker) {
                    if !arms
                        .iter()
                        .any(|(p, _)| matches!(p,check::FlatPat::Con(k,..) if k==nil || k==cons))
                    {
                        continue;
                    }
                    let mut code = format!(
                        "{{ let mut list{n} = {}; match list{n}.pop() {{",
                        emit(scrut)?
                    );
                    for (i, (pat, b)) in arms.iter().enumerate() {
                        let slots = &f.body.arms[&n][i];
                        let bind = |j: usize| slots[j].map_or("_".into(), |s| format!("v{s}"));
                        match pat {
                            check::FlatPat::Con(k, ..) if k == nil => {
                                code.push_str(&format!("None => {},", emit(b)?))
                            }
                            check::FlatPat::Con(k, ..) if k == cons => code.push_str(&format!(
                                "Some({}) => {{ let {} = list{n}; {} }},",
                                bind(0),
                                bind(1),
                                emit(b)?
                            )),
                            _ => fail!("a list match without both constructors"),
                        }
                    }
                    return Ok(code + "} }");
                }
                let user = arms.iter().find_map(|(p, _)| match p {
                    check::FlatPat::Con(k, ..) => constructor(self.checker, k),
                    _ => None,
                });
                if let Some((data, _)) = user {
                    // The scrutinee is evaluated once into its own place; arms read its fields by reference.
                    // A borrowed value is matched where it is, and so is a local the arms do not move.
                    // An arm may move the value only when it holds no reference into it.
                    let moved_inside = |s: usize| {
                        arms.iter().enumerate().any(|(k, (_, b))| {
                            if !f.body.arms[&n][k].iter().flatten().any(|t| self.is_ref(*t)) { return false; }
                            let mut todo = vec![*b];
                            while let Some(m) = todo.pop() {
                                if self.local(m) == Some(s) && self.moves.contains(m) { return true; }
                                todo.extend(parts(&self.checker.unit.core[m].0));
                            }
                            false
                        })
                    };
                    let taken = self.looks[self.owner].takes.contains(&n);
                    let (whole, mut code) = match self.local(*scrut) {
                        _ if taken => (format!("z{n}"), format!("{{ let z{n} = {}; match z{n} {{ ", emit(scrut)?)),
                        Some(s) if self.is_ref(s) => (format!("v{s}"), format!("{{ match v{s} {{ ")),
                        Some(s) if !self.moves.contains(*scrut) && !self.borrowed[self.owner].contains(&s) && !moved_inside(s) => {
                            (format!("v{s}"), format!("{{ match &v{s} {{ "))
                        }
                        _ => (format!("z{n}"), format!("{{ let z{n} = {}; match &z{n} {{ ", emit(scrut)?)),
                    };
                    for (i, (pat, b)) in arms.iter().enumerate() {
                        let slots = &f.body.arms[&n][i];
                        let mut lets = String::new();
                        let pattern = match pat {
                            check::FlatPat::Var(..) => {
                                if let Some(s) = slots.first().copied().flatten() {
                                    lets.push_str(&format!("let v{s} = {whole}.clone(); "));
                                }
                                "_".to_string()
                            }
                            check::FlatPat::Con(k, ..) => {
                                let Some((owner, own)) = constructor(self.checker, k) else {
                                    fail!("the pattern {k} beside {data}")
                                };
                                ensure!(owner == data, "the pattern {k} beside {data}");
                                let mut names = vec![];
                                for (j, own) in own.iter().enumerate() {
                                    match slots.get(j).copied().flatten() {
                                        Some(s) => {
                                            let get = match (own.is_empty(), self.is_ref(s)) {
                                                (true, _) if taken => "",
                                                (false, _) if taken => ".take()",
                                                (true, true) => "",
                                                (false, true) => ".see()",
                                                (true, false) => ".clone()",
                                                (false, false) => ".get()",
                                            };
                                            lets.push_str(&format!("let v{s} = f{j}{get}; "));
                                            names.push(format!("f{j}"));
                                        }
                                        None => names.push("_".into()),
                                    }
                                }
                                if names.is_empty() {
                                    format!("D_{data}::{k}")
                                } else {
                                    format!("D_{data}::{k}({})", names.join(", "))
                                }
                            }
                        };
                        code.push_str(&format!("{pattern} => {{ {lets}{} }} ", emit(b)?));
                    }
                    return Ok(code + "} }");
                }
                let mut code = format!("match {} {{", emit(scrut)?);
                for (i, (pat, b)) in arms.iter().enumerate() {
                    let slot = f.body.arms[&n][i][0].map_or("_".into(), |s| format!("v{s}"));
                    let pattern = match pat {
                        check::FlatPat::Con(k, fields, _)
                            if result(self.checker, k) && fields.len() == 1 =>
                        {
                            format!("{k}({slot})")
                        }
                        check::FlatPat::Var(..) => slot,
                        _ => fail!("this pattern"),
                    };
                    code.push_str(&format!("{pattern} => {},", emit(b)?));
                }
                if let Some(tag) = self.plan.passthrough.get(&n) {
                    code.push_str(&format!("{tag}(other) => {tag}(other),"));
                }
                code + "}"
            }
            C::App(head, args) => self.call(*head, args)?,
            C::Con(k) => match constructor(self.checker, k) {
                Some((data, fields)) if fields.is_empty() => {
                    format!("D_{data}{}::{k}", turbofish(self.checker, self.views, n, &data))
                }
                Some((_, fields)) => self.build(n, k, &[], fields.len())?,
                None if result(self.checker, k) => self.build(n, k, &[], 1)?,
                None => fail!("the constructor {k} outside a list"),
            },
        })
    }
    /// The types of the first `count` arguments of the function at a node, and of its answer.
    fn settled(&self, n: usize, count: usize, name: &str) -> R<(Vec<String>, String)> {
        let types = view(self.checker, self.views, n).and_then(|v| {
            let (args, ret) = split(&v, count)?;
            let args = args.into_iter().map(|a| render_view(self.checker, a)).collect::<Option<Vec<_>>>()?;
            Some((args, render_view(self.checker, ret)?))
        });
        types.ok_or_else(|| format!("not lowered yet: {name} used as a function at this type"))
    }
    /// A constructor given only some of its fields, or none, as a function of the others.
    fn build(&self, n: usize, k: &str, args: &[usize], count: usize) -> R<String> {
        let (types, ret) = self.settled(n, count, k)?;
        let given = args.iter().map(|&a| self.expr(a)).collect::<R<Vec<_>>>()?;
        let (path, own) = match constructor(self.checker, k) {
            Some((data, own)) => (format!("D_{data}{}::{k}", turbofish(self.checker, self.views, n, &data)), own),
            None => (format!("{k}{}", turbofish(self.checker, self.views, n, "Result")), vec![""]),
        };
        Ok(curry(&given, &types[given.len()..], &ret, "std::sync::Arc", |values| fields(&path, &values, &own)))
    }
    fn call(&self, head: usize, args: &[usize]) -> R<String> {
        let f = &self.graph[self.owner];
        if let C::Con(k) = &self.checker.unit.core[head].0 {
            if let Some((data, own)) = constructor(self.checker, k) {
                if args.len() < own.len() {
                    return self.build(head, k, args, own.len());
                }
                ensure!(own.len() == args.len(), "{k} with {} arguments", args.len());
                let mut values = vec![];
                for (&a, own) in args.iter().zip(own) {
                    let v = self.expr(a)?;
                    values.push(if own.is_empty() { v } else { format!("{own}::new({v})") });
                }
                return Ok(format!("D_{data}{}::{k}({})", turbofish(self.checker, self.views, head, &data), values.join(", ")));
            }
            if result(self.checker, k) {
                let &[value] = args else {
                    fail!("{k} with {} arguments", args.len())
                };
                return Ok(format!("{k}{}({})", turbofish(self.checker, self.views, head, "Result"), self.expr(value)?));
            }
            ensure!(
                lists::shapes(self.checker).any(|(_, _, cons)| cons == k),
                "the constructor {k}"
            );
            let &[item, tail] = args else {
                fail!("{k} with {} arguments", args.len())
            };
            return Ok(format!(
                "{{ let item = {}; let mut tail = {}; tail.push(item); tail }}",
                self.expr(item)?,
                self.expr(tail)?
            ));
        }
        if let Some(&target) = f.functions.get(&head) {
            if fusion::run(self.checker, &self.graph[target].target) {
                let [producer] = args else {
                    fail!("run with {} arguments", args.len())
                };
                return self.expr(*producer);
            }
            if self.plan.err.contains(&head) {
                return Ok(format!("Err({})", self.expr(args[0])?));
            }
            if self.plan.ok.contains(&head) {
                return Ok(format!("Ok({})", self.expr(args[0])?));
            }
            return self.direct(target, args, self.plan.calls.contains(&head));
        }
        if let Some(lam) = self.lambda_of(head) {
            return self.apply(lam, args);
        }
        if text_reader(f, head, args.len()) {
            if let C::Text(t) = &self.checker.unit.core[args[0]].0 {
                return Ok(format!("{}usize", t.len()));
            }
            if let Some(s) = self.local(args[0]) {
                return Ok(format!("v{s}.len()"));
            }
        }
        if let Some(reader) = byte_reader(f, head, args.len()) {
            if let Some(Ref::Local(slot)) = f.body.refs.get(&args[0]) {
                if self.borrowed[self.owner].contains(slot) {
                    return Ok(match reader {
                        "bytesLength" => format!("v{slot}.len()"),
                        "bytesAt" => format!("match zstd::text::bytes_at(v{slot}, ({}) as u64) {{ Some(x) => D_Option::Some(x), None => D_Option::None }}", self.expr(args[1])?),
                        _ => format!("match zstd::text::bytes_slice(v{slot}, ({}) as u64, ({}) as u64) {{ Some(x) => D_Option::Some(std::sync::Arc::new(x)), None => D_Option::None }}", self.expr(args[1])?, self.expr(args[2])?),
                    });
                }
            }
        }
        let primitive = match f.body.refs.get(&head) {
            Some(Ref::Global(name)) => check::host_arity(name).map(|n| (name, n)),
            _ => None,
        };
        if let Some((name, takes)) = primitive {
            ensure!(args.len() == takes, "{name} with {} of its {takes} arguments", args.len());
            if !name.starts_with("with") {
                return Ok(format!("zh_{name}({})", args.iter().map(|i| self.expr(*i)).collect::<R<Vec<_>>>()?.join(", ")));
            }
            let body = if let C::Lam(_, inner) = &self.checker.unit.core[args[0]].0 {
                format!("{{ let v{} = (); {} }}", f.body.binds[&args[0]], self.expr(*inner)?)
            } else {
                let Some(&target) = f.functions.get(&args[0]) else { fail!("{name} with a callback that is not a lambda or a named function") };
                let Target::Def(callback) = &self.graph[target].target else { fail!("a class method as the callback of {name}") };
                let (inputs, effect, _, _) = signature(self.checker, callback)?;
                ensure!(inputs.len() == 1 && !effect && peel(self.checker, &self.graph[target]).0.len() == 1, "{callback} as the callback of {name}");
                format!("g{target}(())")
            };
            return Ok(format!("({})", lend(name, &body, false)));
        }
        let values = args.iter().map(|i| self.expr(*i)).collect::<R<Vec<_>>>()?;
        // A function held in a value takes its arguments one at a time.
        let one_by_one: String = values.iter().map(|v| format!("({v})")).collect();
        match f.body.refs.get(&head) {
            Some(Ref::Local(slot)) if !values.is_empty() => return Ok(format!("(v{slot}){one_by_one}")),
            None if !values.is_empty() => return Ok(format!("({}){one_by_one}", self.expr(head)?)),
            _ => {}
        }
        if let Some(Ref::Global(name)) = f.body.refs.get(&head) {
            if let Some(count) = primitive_arity(name) {
                if values.len() < count {
                    let (types, ret) = self.settled(head, count, name)?;
                    return Ok(curry(&values, &types[values.len()..], &ret, "std::sync::Arc", |all| library_call(name, count, &all).unwrap()));
                }
                if values.len() > count {
                    return Ok(format!("({}){}", self.call(head, &args[..count])?, values[count..].iter().map(|v| format!("({v})")).collect::<String>()));
                }
            }
        }
        let values = values.join(", ");
        if let Some(Ref::Global(name)) = f.body.refs.get(&head) {
            if let Some(code) = library_call(name, args.len(), &values) {
                // An empty array, map or set says nothing of what it holds.
                let empty = [("arrayEmpty", "Array"), ("mapEmpty", "Map"), ("setEmpty", "Set")];
                if let Some((_, data)) = empty.iter().find(|(k, _)| k == name) {
                    return Ok(format!("zstd::{name}{}()", turbofish(self.checker, self.views, head, data)));
                }
                return Ok(code);
            }
        }
        ensure!(args.len() == 1, "a call of an unknown function with {} arguments", args.len());
        let name = match f.body.refs.get(&head) {
            Some(Ref::Global(name)) => name,
            _ => fail!("a call of nothing"),
        };
        let op = match name.as_str() {
            "print" => "println",
            "showNat" => "format",
            _ => fail!("the primitive {name}"),
        };
        Ok(format!("{op}!(\"{{}}\", {values})"))
    }
    fn direct(&self, target: usize, args: &[usize], running: bool) -> R<String> {
        let dest = &self.graph[target];
        let takes = peel(self.checker, dest).0.len();
        // A protected recursive call must return here to run its handler.
        let Target::Def(name) = &dest.target else {
            fail!("a class method that is not an Effect run where it is made")
        };
        ensure!(
            signature(self.checker, name)?.1 == running,
            "an Effect from {name} that is stored instead of run where it is made"
        );
        let inputs = inputs(self.checker, name)?;
        let f = &self.graph[self.owner];
        let mut values = vec![];
        for (j, &i) in args.iter().enumerate() {
            // A definition may name fewer parameters than it takes (f x = \y -> ...); the others are owned.
            if j < takes && dest.body.params.get(j).is_some_and(|p| self.looks[target].params.contains(p)) {
                values.push(self.look(i)?);
                continue;
            }
            if j < takes && dest.body.params.get(j).is_some_and(|p| self.borrowed[target].contains(p)) {
                let value = self.expr(i)?;
                values.push(match f.body.refs.get(&i) {
                    Some(Ref::Local(s)) if self.borrowed[self.owner].contains(s) => value,
                    _ => format!("&({value})[..]"),
                });
                continue;
            }
            // A lambda given where a function is expected takes the parameter's written type.
            let typed = match (&self.checker.unit.core[i].0, inputs.get(j).map(|&t| &self.checker.unit.src.types[t].0)) {
                (C::Lam(_, body), Some(TySyn::Fun(a, b, _))) => {
                    let (_, x) = render(self.checker, *a, false, &[])?;
                    let (_, y) = render(self.checker, *b, false, &[])?;
                    let mut code = String::from("{ ");
                    for slot in &f.body.captures[&i] {
                        code.push_str(&format!("let v{slot} = v{slot}.clone(); "));
                    }
                    let inner = self.owning(&f.body.captures[&i], || self.expr(*body))?;
                    Some(code + &format!(
                        "let fun: std::sync::Arc<dyn Fn({x}) -> {y} + Send + Sync> = std::sync::Arc::new(move |v{}: {x}| -> {y} {{ {inner} }}); fun }}",
                        f.body.binds[&i],
                    ))
                }
                _ => None,
            };
            values.push(match typed {
                Some(v) => v,
                None => self.expr(i)?,
            });
        }
        if values.len() < takes {
            let (types, ret) = shape(self.checker, name, takes)?;
            return Ok(curry(&values, &types[values.len()..], &ret, "std::sync::Arc", |all| format!("g{target}({all})")));
        }
        let rest: String = values[takes..].iter().map(|v| format!("({v})")).collect();
        Ok(format!("g{target}({}){rest}", values[..takes].join(", ")))
    }
    fn function(&self) -> R<String> {
        let f = &self.graph[self.owner];
        let Target::Def(name) = &f.target else {
            fail!("a class method left after specialisation")
        };
        if self.owner == 0 {
            ensure!(f.body.params.is_empty(), "main with parameters");
            return Ok(format!("fn main() {{ {} }}\n", self.expr(f.root)?));
        }
        let (slots, root) = peel(self.checker, f);
        ensure!(
            slots.len() == f.body.params.len() || self.sites.is_empty(),
            "{name} loops through parameters written as lambdas"
        );
        let mut body = self.expr(root)?;
        let (mut types, ret) = shape(self.checker, name, slots.len())?;
        // A loop may hand one borrowed parameter a part of another: they all live as long.
        let looped = !self.sites.is_empty() && slots.iter().any(|s| self.looks[self.owner].params.contains(s));
        let life = if self.borrowed[self.owner].is_empty() && !looped { "" } else { "<'b>" };
        let lent = if looped { "&'b " } else { "&" };
        for (slot, ty) in slots.iter().zip(&mut types) {
            if self.borrowed[self.owner].contains(slot) { *ty = "&'b [u8]".into(); }
            if self.looks[self.owner].params.contains(slot) { *ty = if ty == "String" { format!("{lent}str") } else { format!("{lent}{ty}") }; }
        }
        let params = slots
            .iter()
            .zip(types)
            .map(|(slot, t)| format!("mut v{slot}: {t}"))
            .collect::<Vec<_>>();
        if !self.sites.is_empty() {
            body = format!("loop {{ return {body}; }}");
        }
        Ok(format!(
            "fn g{}{life}({}) -> {ret} {{ {body} }}\n",
            self.owner,
            params.join(", ")
        ))
    }
}

/// A definition's parameters with the lambdas its body starts with taken as further parameters
/// (f = \x -> ... is f x = ...), and the body after them.
fn peel(c: &Checker, f: &Function) -> (Vec<usize>, usize) {
    let mut slots = f.body.params.clone();
    let mut root = f.root;
    if f.target != Target::Def("main".into()) {
        while let C::Lam(_, body) = &c.unit.core[root].0 {
            slots.push(f.body.binds[&root]);
            root = *body;
        }
    }
    (slots, root)
}

/// Files, unless the program has a data type of that name: its values carry nothing.
fn capability(c: &Checker, name: &str) -> bool {
    name == "Files" && host_data(c, name).is_empty()
}

/// The written input types of a definition's signature.
fn inputs(c: &Checker, name: &str) -> R<Vec<usize>> {
    let Some(mut ty) = c.unit.decls.iter().find_map(|d| match d {
        check::CDecl::Sig(id, s, _) if id == name => Some(s.ty),
        _ => None,
    }) else {
        fail!("{name} has no type signature")
    };
    let mut out = vec![];
    while let TySyn::Fun(input, next, _) = c.unit.src.types[ty].0 {
        out.push(input);
        ty = next;
    }
    Ok(out)
}

fn signature(c: &Checker, name: &str) -> R<(Vec<String>, bool, String, bool)> {
    let Some(mut ty) = c.unit.decls.iter().find_map(|d| match d {
        check::CDecl::Sig(id, s, _) if id == name => Some(s.ty),
        _ => None,
    }) else {
        fail!("{name} has no type signature")
    };
    let types = &c.unit.src.types;
    let mut inputs = vec![];
    let mut consumes = false;
    while let TySyn::Fun(input, next, _) = types[ty].0 {
        let (effect, arg) = render(c, input, true, &[])?;
        consumes |= effect;
        inputs.push(arg);
        ty = next;
    }
    let (effect, ret) = render(c, ty, true, &[])?;
    Ok((inputs, effect, ret, consumes))
}

/// The types of a definition's own `count` parameters and of its answer, which is a function when its
/// signature names more arguments than it writes out.
fn shape(c: &Checker, name: &str, count: usize) -> R<(Vec<String>, String)> {
    let (mut types, effect, ret, _) = signature(c, name)?;
    ensure!(types.len() >= count, "{name} with parameters its type does not name");
    ensure!(types.len() == count || !effect, "an Effect from {name} behind a function it returns");
    let ret = arrow(&types[count..], &ret, "std::sync::Arc");
    types.truncate(count);
    Ok((types, ret))
}

/// A written type as a Rattle type; vars are the parameters of the data type being declared.
fn render(c: &Checker, t: usize, allow_effect: bool, vars: &[String]) -> R<(bool, String)> {
        let types = &c.unit.src.types;
        Ok(match &types[t].0 {
            TySyn::Var(v) if vars.contains(v) => (false, format!("T_{v}")),
            TySyn::Var(_) => fail!("a generic definition left after specialisation"),
            TySyn::Con(k) if k == "Unit" || capability(c, k) => (false, "()".into()),
            TySyn::Con(k) if k == "Bool" => (false, "bool".into()),
            TySyn::Con(k) if user_data(c, k).is_some_and(|(p, _)| p.is_empty()) => (false, format!("D_{k}")),
            TySyn::App(..) if head(c, t).is_some_and(|k| user_data(c, k).is_some()) => {
                let k = head(c, t).unwrap();
                let mut args = vec![];
                let mut n = t;
                while let TySyn::App(a, b) = types[n].0 {
                    args.push(render(c, b, false, vars)?.1);
                    n = a;
                }
                args.reverse();
                ensure!(user_data(c, k).unwrap().0.len() == args.len(), "the type {k} not fully applied");
                (false, format!("D_{k}<{}>", args.join(", ")))
            }
            TySyn::Con(k) if k == "Nat" => (false, "usize".into()),
            TySyn::Con(k) if lists::shapes(c).any(|(name, _, _)| name == k) => {
                (false, format!("Vec<{UNARY}>"))
            }
            TySyn::Con(k) if k == "Text" => (false, "String".into()),
            TySyn::Con(k) if library_type(k, 0).is_some() => (false, library_type(k, 0).unwrap().into()),
            TySyn::App(a, v) if matches!(&types[*a].0, TySyn::Con(k) if library_type(k, 1).is_some()) => {
                let TySyn::Con(k) = &types[*a].0 else { unreachable!() };
                (false, format!("{}<{}>", library_type(k, 1).unwrap(), render(c, *v, false, vars)?.1))
            }
            TySyn::Fun(a, b, _)
                if [a, b]
                    .iter()
                    .all(|&&i| matches!(&types[i].0, TySyn::Con(k) if k == "Nat")) =>
            {
                (false, UNARY.into())
            }
            TySyn::Fun(a, b, _) => {
                let (_, x) = render(c, *a, false, vars)?;
                let (_, y) = render(c, *b, false, vars)?;
                (false, format!("std::sync::Arc<dyn Fn({x}) -> {y} + Send + Sync>"))
            }
            TySyn::App(a, v) => {
                let TySyn::App(h, e) = types[*a].0 else {
                    fail!("a type constructor of one parameter")
                };
                let TySyn::Con(k) = &types[h].0 else {
                    fail!("a type variable applied to arguments")
                };
                if let Some(rust) = library_type(k, 2) {
                    return Ok((false, format!("{rust}<{}, {}>", render(c, e, false, vars)?.1, render(c, *v, false, vars)?.1)));
                }
                ensure!(
                    k == "Result" || (allow_effect && k == "Effect"),
                    "values of type {k} here"
                );
                let (_, value) = render(c, *v, false, vars)?;
                let (_, error) = render(c, e, false, vars)?;
                (k == "Effect", format!("Result<{value}, {error}>"))
            }
            _ => fail!("this type"),
        })
}

/// A type the checker solved, as a Rattle type, to annotate a constructor whose other type parameters
/// nothing in the program pins down (match Ok 3 with ...: the error type). None when it holds a type
/// variable or a shape this lowering writes otherwise; the constructor is then left as it was.
fn render_view(c: &Checker, v: &check::View) -> Option<String> {
    use check::View;
    let mut args = vec![];
    let mut h = v;
    while let View::App(f, a) = h {
        args.push(a.as_ref());
        h = f;
    }
    args.reverse();
    Some(match h {
        View::Con(k) if args.is_empty() && (k == "Unit" || capability(c, k)) => "()".into(),
        View::Con(k) if args.is_empty() && k == "Bool" => "bool".into(),
        View::Con(k) if args.is_empty() && k == "Nat" => "usize".into(),
        View::Con(k) if args.is_empty() && k == "Text" => "String".into(),
        View::Con(k) if args.is_empty() && lists::shapes(c).any(|(name, _, _)| name == k) => format!("Vec<{UNARY}>"),
        View::Con(k) if library_type(k, args.len()).is_some() => {
            let rendered = args.iter().map(|a| render_view(c, a)).collect::<Option<Vec<_>>>()?;
            let rust = library_type(k, args.len()).unwrap();
            if rendered.is_empty() { rust.into() } else { format!("{rust}<{}>", rendered.join(", ")) }
        }
        View::Con(k) if (k == "Result" || k == "Effect") && args.len() == 2 => {
            format!("Result<{}, {}>", render_view(c, args[1])?, render_view(c, args[0])?)
        }
        View::Con(k) => {
            let (params, _) = user_data(c, k)?;
            if params.len() != args.len() {
                return None;
            }
            if args.is_empty() {
                format!("D_{k}")
            } else {
                format!("D_{k}<{}>", args.iter().map(|a| render_view(c, a)).collect::<Option<Vec<_>>>()?.join(", "))
            }
        }
        View::Fun(a, b, _) if args.is_empty() => {
            let (x, y) = (render_view(c, a)?, render_view(c, b)?);
            if x == "usize" && y == "usize" {
                UNARY.into()
            } else {
                format!("std::sync::Arc<dyn Fn({x}) -> {y} + Send + Sync>")
            }
        }
        _ => return None,
    })
}

/// The generic arguments a constructor of `data` takes, from the type the checker gave `node` (the
/// constructor's own type; its result once all fields are given): "::<..>" or nothing.
fn turbofish(c: &Checker, views: &Views, node: usize, data: &str) -> String {
    let Some(mut v) = view(c, views, node) else { return String::new() };
    while let check::View::Fun(_, b, _) = v {
        v = *b;
    }
    let mut args = vec![];
    let mut h = &v;
    while let check::View::App(f, a) = h {
        args.push(a.as_ref());
        h = f;
    }
    args.reverse();
    if !matches!(h, check::View::Con(k) if k == data) || args.is_empty() {
        return String::new();
    }
    // Rust's Result names the value first, Gaucho's the error first.
    if data == "Result" || data == "Effect" {
        args.reverse();
    }
    match args.iter().map(|a| render_view(c, a)).collect::<Option<Vec<_>>>() {
        Some(r) => format!("::<{}>", r.join(", ")),
        None => String::new(),
    }
}

/// The last core rewrite, shared by code generation and proof export.
pub fn optimise_body(c: &mut Checker, graph: &mut [Function], owner: usize, name: &str) -> R<fusion::Plan> {
    let f = &graph[owner];
    // The core arena is shared. Only rewrite monomorphic definitions.
    ensure!(
        f.dictionaries.is_empty(),
        "{name} needs class dictionaries at run time"
    );
    let mut roots = vec![];
    if owner != 0 {
        let (_, produces, _, consumes) = signature(c, name)?;
        if produces {
            roots.push(f.root);
        }
        if consumes {
            // Specialise only a strict observer: match (run parameter)
            // with no other uses, so eager execution cannot move or repeat work.
            let [slot] = f.body.params.as_slice() else {
                fail!("{name} takes an Effect beside other inputs")
            };
            let C::Match(scrut, _) = &c.unit.core[f.root].0 else {
                fail!("{name} stores the Effect it is given")
            };
            let C::App(head, args) = &c.unit.core[*scrut].0 else {
                fail!("{name} matches on its Effect without running it")
            };
            let runs = f
                .functions
                .get(head)
                .is_some_and(|&t| fusion::run(c, &graph[t].target));
            let only = args.len() == 1
                && matches!(f.body.refs.get(&args[0]), Some(Ref::Local(s)) if s == slot)
                && f.body
                    .refs
                    .values()
                    .filter(|r| matches!(**r, Ref::Local(s) if s == *slot))
                    .count()
                    == 1;
            ensure!(runs && only, "{name} uses its Effect other than by running it once");
        }
    }
    for (node, _) in &c.unit.core {
        let C::App(h, args) = node else { continue };
        let Some(&target) = f.functions.get(h) else {
            continue;
        };
        let dest = &graph[target].target;
        let Target::Def(id) = dest else { continue };
        if fusion::run(c, dest) || signature(c, id)?.3 {
            ensure!(args.len() == 1, "{id} called with {} arguments", args.len());
            roots.push(args[0]);
        }
    }
    Ok(fusion::fuse(c, graph, owner, roots))
}

/// Lowers a checked program, from its linked graph, to one Rattle Rust-dialect source.
/// The checker's core is rewritten in place, so the checker is not reused afterwards.
pub fn lower(c: &mut Checker, views: &Views, graph: &mut Vec<Function>) -> R<String> {
    let mut out = String::from("#![dialect(Rust)]\n") + &enums(c, false, uses_library(graph));
    if uses_library(graph) {
        out.push_str(LIBRARY);
        out.push_str("zstd_pure!();\n");
    }
    if uses_host(graph) {
        out.push_str(&adapter(c, false));
    }
    let mut plans = Vec::new();
    for owner in 0..graph.len() {
        let f = &graph[owner];
        let Target::Def(name) = &f.target else {
            plans.push(None);
            continue;
        };
        let name = name.clone();
        if fusion::run(c, &f.target) {
            plans.push(None);
            continue;
        }
        plans.push(Some(optimise_body(c, graph, owner, &name)?));
    }
    out.push_str(&mutual::emit(c, views, graph, plans)?);
    Ok(out)
}

/// Functions that call each other in tail position share one loop: a state holds whose turn it is and
/// its arguments, so a chain of such calls uses no stack. Only saturated direct calls take part.
mod mutual {
    use super::*;

    pub struct Edge {
        pub target: usize,
        pub site: tail::TailCall,
    }

    pub fn edges(c: &Checker, graph: &[Function], owner: usize) -> Vec<Edge> {
        let f = &graph[owner];
        let mut pending = vec![f.root];
        let mut out = Vec::new();
        while let Some(node) = pending.pop() {
            match &c.unit.core[node].0 {
                C::Let(_, _, last) | C::Seq(_, last) => pending.push(*last),
                C::If(_, a, b) => pending.extend([*a, *b]),
                C::Match(_, arms) => {
                    for (_, arm) in arms { pending.push(*arm); }
                }
                C::App(..) => {
                    let mut head = node;
                    let mut arguments = Vec::new();
                    while let C::App(next, args) = &c.unit.core[head].0 {
                        arguments.extend(args.iter().rev().copied());
                        head = *next;
                    }
                    let Some(&target) = f.functions.get(&head) else { continue };
                    if target != 0 && !arguments.is_empty()
                        && arguments.len() == graph[target].body.params.len() {
                        arguments.reverse();
                        out.push(Edge { target, site: tail::TailCall { node, arguments } });
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The call as a move to the group's next state. Every argument is read before the state changes.
    pub fn jump<F: Fn(usize, &usize) -> R<String>>(id: usize, edge: &Edge, emit: F) -> R<String> {
        let mut code = String::from("{ ");
        let mut args = Vec::new();
        for (i, arg) in edge.site.arguments.iter().enumerate() {
            code.push_str(&format!("let next{i} = {}; ", emit(i, arg)?));
            args.push(format!("next{i}"));
        }
        code.push_str(&format!("state = State{id}::F{}({}); continue; }}", edge.target, args.join(", ")));
        Ok(code)
    }

    /// The groups of functions that reach each other by tail calls. Kosaraju, with explicit stacks even for a long chain of singletons.
    pub fn groups(edges: &[Vec<Edge>]) -> Vec<Vec<usize>> {
        let mut back = vec![Vec::new(); edges.len()];
        let mut seen = vec![false; edges.len()];
        let mut order = Vec::new();
        for start in 0..edges.len() {
            let mut stack = vec![(start, false)];
            while let Some((v, done)) = stack.pop() {
                if done {
                    order.push(v);
                } else if !seen[v] {
                    seen[v] = true;
                    stack.push((v, true));
                    for e in &edges[v] {
                        back[e.target].push(v);
                        stack.push((e.target, false));
                    }
                }
            }
        }
        let mut groups = Vec::new();
        while let Some(v) = order.pop() {
            if !seen[v] { continue; }
            let mut stack = vec![v];
            let mut members = Vec::new();
            while let Some(i) = stack.pop() {
                if seen[i] {
                    seen[i] = false;
                    members.push(i);
                    stack.extend(back[i].iter().copied());
                }
            }
            groups.push(members);
        }
        groups
    }

    pub fn emit(c: &Checker, views: &Views, graph: &[Function], plans: Vec<Option<fusion::Plan>>) -> R<String> {
        let mut edges = Vec::new();
        for i in 0..graph.len() {
            edges.push(if plans[i].is_some() { self::edges(c, graph, i) } else { vec![] });
        }
        let mut plans = plans;
        // Keep the original linked order for programs with no mutual calls.
        let mut chunks = vec![String::new(); graph.len()];
        let components = groups(&edges);
        let borrowed = borrow_bytes(c, graph, &edges, &components);
        let emitted: Vec<bool> = plans.iter().map(|p| p.is_some()).collect();
        let looks = borrow_nodes(c, views, graph, &edges, &components, &emitted);
        for group in components {
            let life = if group.iter().any(|&i| !borrowed[i].is_empty() || group.len() > 1 && !looks[i].params.is_empty()) { "<'b>" } else { "" };
            let id = group[0];
            let out = &mut chunks[id];
            let mut variants = String::new();
            let mut arms = String::new();
            let mut result = None;
            for &owner in &group {
                let Some(plan) = plans[owner].take() else { continue };
                let mut emitter = Emit {
                    borrowed: &borrowed, looks: &looks, owned_here: Default::default(), checker: c, views, plan, graph, owner, moves: Moves(looks[owner].moves.clone()),
                    sites: tail::self_calls(&c.unit.core, graph, owner),
                    jumps: vec![], given: Default::default(),
                };
                if group.len() == 1 {
                    out.push_str(&emitter.function()?);
                    continue;
                }
                for edge in &edges[owner] {
                    if group.contains(&edge.target) {
                        emitter.jumps.push((id, edge));
                    }
                }
                let f = &graph[owner];
                let Target::Def(name) = &f.target else { fail!("method in mutual loop") };
                let (mut types, ret) = shape(c, name, f.body.params.len())?;
                for (slot, ty) in f.body.params.iter().zip(&mut types) {
                    if borrowed[owner].contains(slot) { *ty = "&'b [u8]".into(); }
                    if looks[owner].params.contains(slot) { *ty = if ty == "String" { "&'b str".into() } else { format!("&'b {ty}") }; }
                }
                if let Some(old) = &result {
                    ensure!(old == &ret, "different mutual result types");
                }
                result = Some(ret.clone());
                let mut args = Vec::new();
                let mut params = Vec::new();
                for (i, slot) in f.body.params.iter().enumerate() {
                    args.push(format!("v{slot}"));
                    params.push(format!("v{slot}: {}", types[i]));
                }
                let args = args.join(", ");
                variants.push_str(&format!("F{owner}({}),\n", types.join(", ")));
                out.push_str(&format!("fn g{owner}{life}({}) -> {ret} {{ dispatch{id}(State{id}::F{owner}({args})) }}\n", params.join(", ")));
                arms.push_str(&format!("State{id}::F{owner}({args}) => {{ return {}; }},\n", emitter.expr(f.root)?));
            }
            if let Some(ret) = result {
                out.push_str(&format!("enum State{id}{life} {{ {variants} }}\nfn dispatch{id}{life}(mut state: State{id}{life}) -> {ret} {{ loop {{ match state {{ {arms} }} }} }}\n"));
            }
        }
        Ok(chunks.concat())
    }
}

/// Checks the given sources (library files first), checks captures and links from main for lowering and proof export.
pub fn prepare(files: &[(String, String, bool)]) -> R<(Checker, Vec<Function>)> {
    let mut c = check::check_sources(files).map_err(|(r, names)| {
        format!("{} {}", check::place(r.loc, &names), r.message)
    })?;
    crate::capture::check(&c.unit.src).map_err(|r| {
        format!("{}:{}:{}: {}", files[r.at.file as usize].0, r.at.line, r.at.col, crate::syntax::modules::shown(files, &r.message))
    })?;
    let graph = linked::link(&mut c)?;
    for f in &graph[1..] {
        if let Target::Def(name) = &f.target {
            sign(&mut c, name)?;
        }
    }
    Ok((c, graph))
}

/// Gives a definition written without a type signature the one the checker inferred, so every lowering
/// reads it like a written one. Only adds: indices of earlier declarations and types stay valid.
fn sign(c: &mut Checker, name: &str) -> R<()> {
    if c.unit.decls.iter().any(|d| matches!(d, check::CDecl::Sig(id, _, _) if id == name)) {
        return Ok(());
    }
    let Some(at) = c.unit.decls.iter().find_map(|d| match d {
        check::CDecl::Def(d) if d.name == name => Some(d.at),
        _ => None,
    }) else {
        fail!("{name} has no definition")
    };
    let scheme = c.scheme_view(name)?;
    let mut given = vec![];
    for (class, args) in &scheme.given {
        let args = args.iter().map(|a| written(c, a, at)).collect();
        given.push(Constraint { class: class.clone(), args, at });
    }
    let ty = written(c, &scheme.ty, at);
    c.unit.decls.push(check::CDecl::Sig(name.to_string(), Scheme { given, ty }, at));
    Ok(())
}

/// A type the checker settled, as if it had been written in the source.
fn written(c: &mut Checker, view: &View, at: At) -> usize {
    let ty = match view {
        View::Con(k) => TySyn::Con(k.clone()),
        View::Rigid(r) => TySyn::Var(format!("t{r}")),
        View::App(f, a) => TySyn::App(written(c, f, at), written(c, a, at)),
        View::Fun(a, b, labels) => {
            let row = if labels.is_empty() { None } else { Some(labels.join(", ")) };
            TySyn::Fun(written(c, a, at), written(c, b, at), row)
        }
    };
    c.unit.src.types.push((ty, at));
    c.unit.src.types.len() - 1
}

pub fn compile(files: &[(String, String, bool)]) -> R<String> {
    whole(files).map_err(|e| crate::syntax::modules::shown(files, &e))
}

fn whole(files: &[(String, String, bool)]) -> R<String> {
    let (mut c, graph) = prepare(files)?;
    let (mut graph, views) = concrete(&mut c, graph)?;
    lowered(files, &mut c, &views, &mut graph).map_err(|mut e| {
        // A concrete version is refused under the name its function has in the source.
        while let Some((name, rest)) = e.split_once('@').and_then(|(a, b)| Some((a, b.split_once('@')?.1))) {
            e = format!("{name}{rest}");
        }
        e
    })
}

fn lowered(files: &[(String, String, bool)], c: &mut Checker, views: &Views, graph: &mut Vec<Function>) -> R<String> {
    if io::uses_io(graph) {
        return io::lower(c, views, graph);
    }
    // Typed lowering first: it keeps fused effects and loops. A program it refuses that still carries
    // class dictionaries goes, checked afresh (typed lowering rewrites the core), to the shared form.
    match lower(c, views, graph) {
        Ok(code) => Ok(code),
        // So does one that calls class methods only at concrete types (checkedAdd on U8): typed lowering
        // takes no method as a value, the shared form does.
        Err(_) if graph.iter().any(|f| !f.dictionaries.is_empty() || matches!(f.target, Target::Method { .. })) => {
            let (c, graph) = prepare(files)?;
            crate::specialise::program(&c, &graph)
        }
        Err(e) => Err(e),
    }
}

/// Gives every generic function one copy per set of types it is used at, each with its own body, node
/// types and written signature, so the typed lowerings only meet concrete types. A function that takes
/// class dictionaries stays as it is, and so does one that such a function calls at its own type
/// variables. A program with no generic function comes back unchanged.
fn concrete(c: &mut Checker, graph: Vec<Function>) -> R<(Vec<Function>, Views)> {
    let mut views = Views::new();
    let mut schemes = vec![];
    for f in &graph {
        let generic = match &f.target {
            Target::Def(name) if name != "main" && f.dictionaries.is_empty() && !fusion::run(c, &f.target) => {
                let ty = c.scheme_view(name)?.ty;
                if closed(&ty) { None } else { Some(ty) }
            }
            _ => None,
        };
        schemes.push(generic);
    }
    if schemes.iter().all(|s| s.is_none()) {
        return Ok((graph, views));
    }
    // Every version made: the function it comes from, the types it stands for, and itself.
    let mut made: Vec<(usize, Vec<(usize, View)>, Function)> = graph.into_iter().enumerate().map(|(i, f)| (i, vec![], f)).collect();
    let mut reached = vec![0];
    let mut next = 0;
    while next < reached.len() {
        let at = reached[next];
        next += 1;
        let mut heads: Vec<(usize, usize)> = made[at].2.functions.iter().map(|(&h, &t)| (h, t)).collect();
        heads.sort_unstable();
        for (head, target) in heads {
            let mut to = target;
            if let (Some(scheme), Some(used)) = (&schemes[target], view(c, &views, head)) {
                let mut types = vec![];
                if closed(&used) && stands_for(scheme, &used, &mut types) {
                    to = match made.iter().skip(schemes.len()).position(|m| m.0 == target && m.1 == types) {
                        Some(i) => i + schemes.len(),
                        None => {
                            ensure!(made.len() < 20_000, "generic functions used at more than 20000 sets of types");
                            let Target::Def(name) = &made[target].2.target else { unreachable!() };
                            let name = format!("{name}@{}@", made.len());
                            let ty = replaced(scheme, &types);
                            let copy = version(c, &mut views, &made[target].2, &types, name, &ty);
                            made.push((target, types, copy));
                            made.len() - 1
                        }
                    };
                }
            }
            made[at].2.functions.insert(head, to);
            if !reached.contains(&to) {
                reached.push(to);
            }
        }
    }
    // Number what main still reaches, versions beside the function they come from.
    reached.sort_by_key(|&i| (made[i].0, i));
    let place: std::collections::HashMap<usize, usize> = reached.iter().enumerate().map(|(new, &old)| (old, new)).collect();
    let mut made: Vec<Option<Function>> = made.into_iter().map(|m| Some(m.2)).collect();
    let mut out = vec![];
    for i in reached {
        let mut f = made[i].take().unwrap();
        f.functions.values_mut().for_each(|t| *t = place[&*t]);
        out.push(f);
    }
    Ok((out, views))
}

/// A copy of a function's body under a name and signature of its own, its nodes typed at `types`.
fn version(c: &mut Checker, views: &mut Views, f: &Function, types: &[(usize, View)], name: String, ty: &View) -> Function {
    let root = c.unit.copy(f.root);
    let mut now = std::collections::HashMap::new();
    let mut pending = vec![(f.root, root)];
    while let Some((old, new)) = pending.pop() {
        now.insert(old, new);
        pending.extend(parts(&c.unit.core[old].0).into_iter().zip(parts(&c.unit.core[new].0)));
        if let Some(v) = c.node_view(old) {
            views.insert(new, replaced(&v, types));
        }
    }
    let mut body = f.body.clone();
    body.refs = f.body.refs.iter().map(|(n, x)| (now[n], x.clone())).collect();
    body.binds = f.body.binds.iter().map(|(n, x)| (now[n], *x)).collect();
    body.arms = f.body.arms.iter().map(|(n, x)| (now[n], x.clone())).collect();
    body.captures = f.body.captures.iter().map(|(n, x)| (now[n], x.clone())).collect();
    let at = c.unit.core[f.root].1;
    let ty = written(c, ty, at);
    c.unit.decls.push(check::CDecl::Sig(name.clone(), Scheme { given: vec![], ty }, at));
    Function {
        target: Target::Def(name),
        dictionaries: vec![],
        root,
        body,
        functions: f.functions.iter().map(|(n, &t)| (now[n], t)).collect(),
    }
}

/// The expressions directly inside one.
fn parts(e: &C) -> Vec<usize> {
    match e {
        C::App(h, args) => std::iter::once(*h).chain(args.iter().copied()).collect(),
        C::Lam(_, b) => vec![*b],
        C::Let(_, a, b) | C::Seq(a, b) | C::Op(_, a, b) => vec![*a, *b],
        C::If(a, b, d) => vec![*a, *b, *d],
        C::Match(s, arms) => std::iter::once(*s).chain(arms.iter().map(|x| x.1)).collect(),
        C::Nat(_) | C::Text(_) | C::Bool(_) | C::Unit | C::Var(_) | C::Con(_) => vec![],
    }
}

/// Whether a type holds no type variable.
fn closed(v: &View) -> bool {
    match v {
        View::Con(_) => true,
        View::Rigid(_) => false,
        View::App(a, b) | View::Fun(a, b, _) => closed(a) && closed(b),
    }
}

/// Finds what each type variable of `scheme` stands for where it is used at `used`.
fn stands_for(scheme: &View, used: &View, types: &mut Vec<(usize, View)>) -> bool {
    match (scheme, used) {
        (View::Rigid(r), _) => match types.iter().find(|t| t.0 == *r) {
            Some(t) => t.1 == *used,
            None => {
                types.push((*r, used.clone()));
                true
            }
        },
        (View::Con(a), View::Con(b)) => a == b,
        (View::App(a, b), View::App(x, y)) | (View::Fun(a, b, _), View::Fun(x, y, _)) => {
            stands_for(a, x, types) && stands_for(b, y, types)
        }
        _ => false,
    }
}

fn replaced(v: &View, types: &[(usize, View)]) -> View {
    match v {
        View::Con(_) => v.clone(),
        View::Rigid(r) => types.iter().find(|t| t.0 == *r).map_or(v.clone(), |t| t.1.clone()),
        View::App(a, b) => View::App(Box::new(replaced(a, types)), Box::new(replaced(b, types))),
        View::Fun(a, b, l) => View::Fun(Box::new(replaced(a, types)), Box::new(replaced(b, types)), l.clone()),
    }
}

/// Programs that use Io: each Io value is a reusable description run by the worker pool
/// of lang/runtime/fiber (fiber.rt, then io.rt), with race, both, timeout, start, join,
/// cancel and guarantee as its primitives. Values are typed from the signatures.
pub mod io {
    use super::R;
    use crate::bindings::Ref;
    use crate::check::{self, Checker, FlatPat, Target, C};
    use crate::linked::Function;
    use crate::syntax::TySyn;

    const FIBER: &str = include_str!("runtime/fiber.rt");
    const GLUE: &str = include_str!("runtime/io.rt");

    fn primitive(name: &str) -> Option<&'static str> {
        Some(match name {
            "ioPure" => "zio_pure",
            "ioBind" => "zio_bind",
            "ioBoth" => "zio_both",
            "ioPrint" => "zio_print",
            "ioRace" => "zio_race",
            "ioTimeout" => "zio_timeout",
            "ioSleep" => "zio_sleep",
            "ioGuarantee" => "zio_guarantee",
            "ioNever" => "zio_never",
            "ioStart" => "zio_start",
            "ioJoin" => "zio_join",
            "ioCancel" => "zio_cancel",
            "ioRun" => "zio_run",
            _ => return None,
        })
    }

    pub fn uses_io(graph: &[Function]) -> bool {
        graph.iter().any(|f| {
            f.body
                .refs
                .values()
                .any(|r| matches!(r, Ref::Global(k) if primitive(k).is_some()))
        })
    }

    /// A written type as a Rattle type. sub replaces a class's type variable by an instance's written
    /// argument (f by Effect e); every other variable v stays generic as T_v.
    pub(super) fn ty(c: &Checker, n: usize, sub: &[(String, usize)]) -> R<String> {
        let types = &c.unit.src.types;
        if let TySyn::Fun(a, b, _) = types[n].0 {
            return Ok(format!("Arc<dyn Fn({}) -> {} + Send + Sync>", ty(c, a, sub)?, ty(c, b, sub)?));
        }
        let mut args = vec![];
        let mut h = n;
        while let TySyn::App(f, x) = types[h].0 {
            args.push(ty(c, x, sub)?);
            h = f;
        }
        args.reverse();
        let mut head = match &types[h].0 {
            TySyn::Var(v) => match sub.iter().find(|(k, _)| k == v) {
                // The instance's argument is written in its own variables: no further substitution.
                Some(&(_, t)) => ty(c, t, &[])?,
                None => format!("T_{v}"),
            },
            TySyn::Con(k) => match k.as_str() {
                "Unit" => "()".into(),
                _ if super::capability(c, k) => "()".into(),
                "Nat" => "usize".into(),
                "Text" => "String".into(),
                "Bool" => "bool".into(),
                "Io" => "D_Io".into(),
                "Fiber" => "D_Fiber".into(),
                _ if super::library_type(k, args.len()).is_some() => super::library_type(k, args.len()).unwrap().into(),
                _ if super::data_in(c, k, true).is_some() => format!("D_{k}"),
                _ => fail!("the type {k} in an Io program"),
            },
            _ => unreachable!(),
        };
        if args.is_empty() {
            return Ok(head);
        }
        // An instance argument may already carry arguments of its own (Effect e): add to its list.
        if let Some(open) = head.strip_suffix('>') {
            head = format!("{open}, {}>", args.join(", "));
        } else {
            head = format!("{head}<{}>", args.join(", "));
        }
        Ok(head)
    }

    /// A type the checker solved, as a Rattle type of an Io program: what nothing pins down is Unit. None when it
    /// holds a type variable of the definition; Rattle then infers the type as before.
    fn solved(c: &Checker, v: &check::View) -> Option<String> {
        use check::View;
        let mut args = vec![];
        let mut h = v;
        while let View::App(f, a) = h {
            args.push(solved(c, a)?);
            h = f;
        }
        args.reverse();
        let head = match h {
            View::Con(k) => match (k.as_str(), args.len()) {
                ("Unit", 0) => "()".into(),
                (_, 0) if super::capability(c, k) => "()".into(),
                ("Nat", 0) => "usize".into(),
                ("Text", 0) => "String".into(),
                ("Bool", 0) => "bool".into(),
                ("Io", 1) => "D_Io".into(),
                ("Fiber", 1) => "D_Fiber".into(),
                (_, n) if super::library_type(k, n).is_some() => super::library_type(k, n).unwrap().to_string(),
                (_, n) if super::data_in(c, k, true).is_some_and(|d| d.0.len() == n) => format!("D_{k}"),
                _ => return None,
            },
            View::Fun(a, b, _) if args.is_empty() => {
                return Some(format!("Arc<dyn Fn({}) -> {} + Send + Sync>", solved(c, a)?, solved(c, b)?));
            }
            _ => return None,
        };
        Some(if args.is_empty() { head } else { format!("{head}<{}>", args.join(", ")) })
    }

    /// ": T" for a place holding the value of `node`, so a value nobody reads still has a type. A function
    /// is left to Rattle: its closure already names what it takes and gives.
    fn annotation(c: &Checker, views: &super::Views, node: usize) -> String {
        match super::view(c, views, node) {
            Some(v @ (check::View::App(..) | check::View::Con(_))) => solved(c, &v).map_or(String::new(), |t| format!(": {t}")),
            _ => String::new(),
        }
    }

    /// "::<..>" for a constructor of a data type or an empty value, from the type its result has.
    fn type_arguments(c: &Checker, views: &super::Views, node: usize) -> String {
        let Some(mut v) = super::view(c, views, node) else { return String::new() };
        while let check::View::Fun(_, b, _) = v {
            v = *b;
        }
        let mut args = vec![];
        let mut h = &v;
        while let check::View::App(f, a) = h {
            let Some(t) = solved(c, a) else { return String::new() };
            args.push(t);
            h = f;
        }
        args.reverse();
        if args.is_empty() { String::new() } else { format!("::<{}>", args.join(", ")) }
    }

    /// The generic parameters a list of rendered types uses, in order of first appearance, with bounds.
    fn bounds(types: &[&String]) -> String {
        let mut vs: Vec<String> = vec![];
        for t in types {
            let mut rest = t.as_str();
            while let Some(i) = rest.find("T_") {
                let tail = &rest[i..];
                let end = tail[2..].find(|ch: char| !ch.is_alphanumeric() && ch != '_').map_or(tail.len(), |e| e + 2);
                let v = tail[..end].to_string();
                if !vs.contains(&v) {
                    vs.push(v);
                }
                rest = &tail[end..];
            }
        }
        if vs.is_empty() {
            return String::new();
        }
        let b: Vec<_> = vs.iter().map(|v| format!("{v}: Clone + Send + Sync + 'static")).collect();
        format!("<{}>", b.join(", "))
    }

    /// The i-th instance declaration: its class and written arguments (instances load in declaration order).
    fn instance(c: &Checker, i: usize) -> R<(&String, &Vec<usize>)> {
        c.unit
            .decls
            .iter()
            .filter_map(|d| match d {
                check::CDecl::Instance(class, args, _, _) => Some((class, args)),
                _ => None,
            })
            .nth(i)
            .ok_or_else(|| format!("not lowered yet: instance {i} without a declaration"))
    }

    /// Generic bounds, parameter types and result type of a linked function, its class variables
    /// replaced by the instances its dictionaries name.
    fn signature(c: &Checker, f: &Function) -> R<(String, Vec<String>, String)> {
        let (mut t, sub, label) = match &f.target {
            Target::Def(name) => {
                let Some(scheme) = c.unit.decls.iter().find_map(|d| match d {
                    check::CDecl::Sig(id, s, _) if id == name => Some(s),
                    _ => None,
                }) else {
                    fail!("{name} has no type signature")
                };
                ensure!(scheme.given.len() == f.dictionaries.len(), "{name} with dictionaries its signature does not ask for");
                let mut sub = vec![];
                for (g, &d) in scheme.given.iter().zip(&f.dictionaries) {
                    let (_, args) = instance(c, d)?;
                    for (&a, &x) in g.args.iter().zip(args) {
                        if let TySyn::Var(v) = &c.unit.src.types[a].0 {
                            sub.push((v.clone(), x));
                        }
                    }
                }
                (scheme.ty, sub, name.clone())
            }
            Target::Method { instance: i, member } => {
                let d = c.member(*i, *member);
                let (class, args) = instance(c, *i)?;
                let Some((params, method)) = c.unit.decls.iter().find_map(|x| match x {
                    check::CDecl::Class(n, params, _, methods, _) if n == class => {
                        methods.iter().find(|m| m.name == d.name).map(|m| (params, m))
                    }
                    _ => None,
                }) else {
                    fail!("the method {} of {class}", d.name)
                };
                ensure!(method.scheme.given.is_empty(), "the method {} with constraints of its own", d.name);
                let sub = params.iter().map(|(p, _)| p.clone()).zip(args.iter().copied()).collect();
                (method.scheme.ty, sub, d.name.clone())
            }
        };
        let mut args = Vec::new();
        for _ in &f.body.params {
            let TySyn::Fun(a, b, _) = c.unit.src.types[t].0 else {
                fail!("{label} takes more arguments than its signature")
            };
            args.push(ty(c, a, &sub)?);
            t = b;
        }
        let ret = ty(c, t, &sub)?;
        let all: Vec<&String> = args.iter().chain(std::iter::once(&ret)).collect();
        let mut generic = bounds(&all);
        if super::links(c) {
            generic = generic.replace("'static", "'static + ZGroup");
        }
        Ok((generic, args, ret))
    }

    struct Emit<'a> {
        /// Tail calls within a group that shares one loop.
        jumps: Vec<(usize, &'a super::mutual::Edge)>,
        c: &'a Checker,
        views: &'a super::Views,
        f: &'a Function,
        graph: &'a [Function],
        /// Reads that are a local's last on their path: they move the value, so an array pushed to
        /// at its last use is not copied first.
        moves: super::Moves,
    }
    impl Emit<'_> {
        fn expr(&self, n: usize) -> R<String> {
            let body = &self.f.body;
            let e = |i: &usize| self.expr(*i);
            if let Some((id, edge)) = self.jumps.iter().find(|(_, x)| x.site.node == n) {
                return super::mutual::jump(*id, edge, |_, i| e(i));
            }
            Ok(match &self.c.unit.core[n].0 {
                C::Nat(k) => format!("{k}usize"),
                C::Text(t) => format!("String::from({t:?})"),
                C::Unit => "()".into(),
                C::Bool(b) => b.to_string(),
                C::Var(_) => match &body.refs[&n] {
                    Ref::Local(s) if self.moves.contains(n) => format!("v{s}"),
                    Ref::Local(s) => format!("copy_slot(&v{s})"),
                    _ => match self.f.functions.get(&n) {
                        Some(&t) if !self.graph[t].body.params.is_empty() => self.curried(t, &[])?,
                        None => match &body.refs[&n] {
                            Ref::Global(k) if self.arity(n, k) > 0 => self.primitive(n, k, &[])?,
                            _ => self.call(n, &[])?,
                        },
                        _ => self.call(n, &[])?,
                    },
                },
                C::App(h, args) => self.call(*h, args)?,
                C::Lam(_, x) => {
                    let mut out = String::from("{ ");
                    for s in &body.captures[&n] {
                        out.push_str(&format!("let v{s}=copy_slot(&v{s}); "));
                    }
                    // A function that takes or gives a function says so: Rattle would not work it out.
                    let slot = body.binds[&n];
                    let written = match super::view(self.c, self.views, n) {
                        Some(check::View::Fun(a, b, _)) if [&a, &b].iter().any(|t| matches!(***t, check::View::Fun(..))) => solved(self.c, &a).zip(solved(self.c, &b)),
                        _ => None,
                    };
                    match written {
                        Some((a, b)) => format!("{out}let f: {} = Arc::new(move |v{slot}: {a}| -> {b} {{ {} }}); f }}", super::arrow(&[a.clone()], &b, "Arc"), e(x)?),
                        None => format!("{out}Arc::new(move |v{slot}| {{ {} }}) }}", e(x)?),
                    }
                }
                C::Let(_, a, b) => format!("{{ let v{}{}={}; {} }}", body.binds[&n], annotation(self.c, self.views, *a), e(a)?, e(b)?),
                C::Seq(a, b) => format!("{{ {}; {} }}", e(a)?, e(b)?),
                C::If(a, b, d) => format!("if {} {{ {} }} else {{ {} }}", e(a)?, e(b)?, e(d)?),
                C::Op(op, a, b) => match op.as_str() {
                    "++" => format!("{{ let mut zl: String = {}; let zr: String = {}; zl.push_str(&zr); zl }}", e(a)?, e(b)?),
                    "+" | "*" | "==" | "<" => format!("({} {op} {})", e(a)?, e(b)?),
                    "-" => format!("({}).saturating_sub({})", e(a)?, e(b)?),
                    _ => fail!("the operator {op} in an Io program"),
                },
                C::Match(x, arms) => {
                    // Evaluated once into its own place; arms read its fields by reference.
                    let mut out = format!("{{ let z{n}{} = {}; match &z{n} {{ ", annotation(self.c, self.views, *x), e(x)?);
                    for (i, (pat, b)) in arms.iter().enumerate() {
                        let slots = &body.arms[&n][i];
                        let mut lets = String::new();
                        let p = match pat {
                            FlatPat::Var(..) => {
                                if let Some(s) = slots.first().copied().flatten() {
                                    lets.push_str(&format!("let v{s} = z{n}.clone(); "));
                                }
                                "_".to_string()
                            }
                            FlatPat::Con(k, ..) => {
                                let Some((data, own)) = super::constructor_in(self.c, k, true) else {
                                    fail!("a match on {k} in an Io program")
                                };
                                let mut names = vec![];
                                for (j, own) in own.iter().enumerate() {
                                    match slots.get(j).copied().flatten() {
                                        Some(s) => {
                                            let get = if own.is_empty() { "clone" } else { "get" };
                                            lets.push_str(&format!("let v{s} = f{j}.{get}(); "));
                                            names.push(format!("f{j}"));
                                        }
                                        None => names.push("_".into()),
                                    }
                                }
                                if names.is_empty() {
                                    format!("D_{data}::{k}")
                                } else {
                                    format!("D_{data}::{k}({})", names.join(", "))
                                }
                            }
                        };
                        out.push_str(&format!("{p} => {{ {lets}{} }} ", e(b)?));
                    }
                    out + "} }"
                }
                C::Con(k) => match super::constructor_in(self.c, k, true) {
                    Some((data, own)) if own.is_empty() => format!("D_{data}{}::{k}", type_arguments(self.c, self.views, n)),
                    Some((_, own)) => self.build(n, k, &[], own.len())?,
                    None => fail!("the constructor {k} in an Io program"),
                },
                _ => fail!("an expression of this kind in an Io program"),
            })
        }
        // A named function as a value, given some of its arguments or none: one-argument closures typed
        // from its signature.
        fn curried(&self, t: usize, given: &[String]) -> R<String> {
            let (bounds, args, ret) = signature(self.c, &self.graph[t])?;
            ensure!(bounds.is_empty(), "a generic function used as a value in an Io program");
            Ok(super::curry(given, &args[given.len()..], &ret, "Arc", |all| format!("g{t}({all})")))
        }
        /// The types of the first `count` arguments of the function at a node, and of its answer.
        fn settled(&self, n: usize, count: usize, name: &str) -> R<(Vec<String>, String)> {
            let types = super::view(self.c, self.views, n).and_then(|v| {
                let (args, ret) = super::split(&v, count)?;
                let args = args.into_iter().map(|a| solved(self.c, a)).collect::<Option<Vec<_>>>()?;
                Some((args, solved(self.c, ret)?))
            });
            types.ok_or_else(|| format!("not lowered yet: {name} used as a function at this type in an Io program"))
        }
        /// How many arguments a primitive takes; what an Io primitive gives is never a function.
        fn arity(&self, n: usize, name: &str) -> usize {
            if check::host_arity(name).is_some() {
                return 0;
            }
            super::primitive_arity(name).unwrap_or_else(|| {
                let mut count = 0;
                let mut v = super::view(self.c, self.views, n);
                while let Some(check::View::Fun(_, b, _)) = v {
                    count += 1;
                    v = Some(*b);
                }
                count
            })
        }
        fn primitive(&self, n: usize, name: &str, given: &[String]) -> R<String> {
            let count = self.arity(n, name);
            let (types, ret) = self.settled(n, count, name)?;
            ensure!(super::primitive_arity(name).is_some() || primitive(name).is_some(), "the primitive {name} in an Io program");
            Ok(super::curry(given, &types[given.len()..], &ret, "Arc", |all| match name {
                "showNat" => format!("format!(\"{{}}\", {all})"),
                _ => super::library_call(name, count, &all).unwrap_or_else(|| format!("{}({all})", primitive(name).unwrap_or(name))),
            }))
        }
        /// A constructor given only some of its fields, or none, as a function of the others.
        fn build(&self, n: usize, k: &str, given: &[String], count: usize) -> R<String> {
            let (types, ret) = self.settled(n, count, k)?;
            let Some((data, own)) = super::constructor_in(self.c, k, true) else {
                fail!("the constructor {k} in an Io program")
            };
            let path = format!("D_{data}{}::{k}", type_arguments(self.c, self.views, n));
            Ok(super::curry(given, &types[given.len()..], &ret, "Arc", |all| super::fields(&path, &all, &own)))
        }
        fn lend(&self, name: &str, callback: usize) -> R<String> {
            let body = if let C::Lam(_, inner) = &self.c.unit.core[callback].0 {
                format!("{{ let v{} = (); {} }}", self.f.body.binds[&callback], self.expr(*inner)?)
            } else {
                let Some(&t) = self.f.functions.get(&callback) else { fail!("{name} with a callback that is not a lambda or a named function") };
                ensure!(self.graph[t].body.params.len() == 1, "the callback of {name}, which takes other than one argument");
                format!("g{t}(())")
            };
            Ok(format!("({})", super::lend(name, &body, true)))
        }
        fn call(&self, h: usize, args: &[usize]) -> R<String> {
            if let (None, Some(Ref::Global(name))) = (self.f.functions.get(&h), self.f.body.refs.get(&h)) {
                if let Some(takes) = check::host_arity(name) {
                    ensure!(args.len() == takes, "{name} with {} of its {takes} arguments", args.len());
                    if name.starts_with("with") {
                        return self.lend(name, args[0]);
                    }
                    return Ok(format!("zh_{name}({})", args.iter().map(|&a| self.expr(a)).collect::<R<Vec<_>>>()?.join(", ")));
                }
            }
            let mut values = Vec::new();
            for &a in args {
                values.push(self.expr(a)?);
            }
            if let C::Con(k) = &self.c.unit.core[h].0 {
                let Some((data, own)) = super::constructor_in(self.c, k, true) else {
                    fail!("the constructor {k} in an Io program")
                };
                if values.len() < own.len() {
                    return self.build(h, k, &values, own.len());
                }
                ensure!(own.len() == values.len(), "{k} with {} arguments", values.len());
                let fields: Vec<String> = values
                    .into_iter()
                    .zip(own)
                    .map(|(v, own)| if own.is_empty() { v } else { format!("{own}::new({v})") })
                    .collect();
                return Ok(format!("D_{data}{}::{k}({})", type_arguments(self.c, self.views, h), fields.join(", ")));
            }
            // A function held in a value takes its arguments one at a time.
            let each = |from: usize| values[from..].iter().map(|v| format!("({v})")).collect::<String>();
            if let Some(&t) = self.f.functions.get(&h) {
                let takes = self.graph[t].body.params.len();
                if values.len() < takes {
                    return self.curried(t, &values);
                }
                return Ok(format!("g{t}({}){}", values[..takes].join(", "), each(takes)));
            }
            if let Some(Ref::Global(k)) = self.f.body.refs.get(&h) {
                let takes = self.arity(h, k);
                if values.len() < takes {
                    return self.primitive(h, k, &values);
                }
                if values.len() > takes && super::primitive_arity(k).is_some() {
                    return Ok(format!("({}){}", self.call(h, &args[..takes])?, each(takes)));
                }
            }
            let one_by_one = each(0);
            let values = values.join(", ");
            let name = match self.f.body.refs.get(&h) {
                Some(Ref::Local(s)) => return Ok(format!("(v{s}){one_by_one}")),
                Some(Ref::Global(k)) => k.as_str(),
                // A function made where it is called, such as a use of a local function at a type of its own.
                None => {
                    return Ok(format!("({}){one_by_one}", self.expr(h)?));
                }
            };
            Ok(match name {
                "print" => format!("println!(\"{{}}\", {values})"),
                "showNat" => format!("format!(\"{{}}\", {values})"),
                "arrayEmpty" | "mapEmpty" | "setEmpty" if args.is_empty() => format!("zstd::{name}{}()", type_arguments(self.c, self.views, h)),
                _ if super::library_call(name, args.len(), &values).is_some() => super::library_call(name, args.len(), &values).unwrap(),
                _ => match primitive(name) {
                    Some(op) if args.is_empty() => format!("{op}{}()", type_arguments(self.c, self.views, h)),
                    Some(op) => format!("{op}({values})"),
                    None => fail!("the primitive {name} in an Io program"),
                },
            })
        }
    }

    pub fn lower(c: &Checker, views: &super::Views, graph: &[Function]) -> R<String> {
        let mut out = format!("#![dialect(Rust)]\n{FIBER}\n{GLUE}\n");
        out.push_str(&super::enums(c, true, super::uses_library(graph)));
        if super::uses_library(graph) {
            out.push_str(super::LIBRARY);
            out.push_str("zstd_io!();\n");
        }
        if super::uses_host(graph) {
            out.push_str(&super::adapter(c, true));
        }
        let mut loops: std::collections::BTreeMap<usize, Vec<(String, String, String)>> = Default::default();
        out.push_str("fn copy_slot<T: Clone>(x: &T) -> T { x.clone() }\n");
        // Functions that call themselves or each other last run in one loop. A function with type
        // variables of its own keeps plain calls.
        let mut signatures = vec![(String::new(), vec![], String::new())];
        for f in &graph[1..] {
            let s = signature(c, f)?;
            ensure!(s.1.len() == f.body.params.len(), "a function shorter than its signature");
            signatures.push(s);
        }
        let mut edges: Vec<_> = (0..graph.len()).map(|i| super::mutual::edges(c, graph, i)).collect();
        for (i, found) in edges.iter_mut().enumerate() {
            found.retain(|e| signatures[i].0.is_empty() && signatures[e.target].0.is_empty() && signatures[i].2 == signatures[e.target].2);
        }
        let mut group_of = vec![0; graph.len()];
        for group in super::mutual::groups(&edges) {
            let looped = group.len() > 1 || edges[group[0]].iter().any(|e| e.target == group[0]);
            if looped {
                group.iter().for_each(|&i| group_of[i] = group[0]);
            }
        }
        for (i, f) in graph.iter().enumerate() {
            let id = group_of[i];
            let jumps = edges[i].iter().filter(|e| id != 0 && group_of[e.target] == id).map(|e| (id, e)).collect();
            let expr = Emit { jumps, c, views, f, graph, moves: super::last_uses(c, f) }.expr(f.root)?;
            if i == 0 {
                ensure!(f.body.params.is_empty(), "main with parameters");
                out.push_str(&format!("fn main() {{ {expr} }}\n"));
                continue;
            }
            let (bounds, types, ret) = &signatures[i];
            let params: Vec<_> = f.body.params.iter().zip(types).map(|(s, t)| format!("v{s}: {t}")).collect();
            let params = params.join(", ");
            if id == 0 {
                out.push_str(&format!("fn g{i}{bounds}({params}) -> {ret} {{ {expr} }}\n"));
                continue;
            }
            let names: Vec<_> = f.body.params.iter().map(|s| format!("v{s}")).collect();
            let names = names.join(", ");
            out.push_str(&format!("fn g{i}({params}) -> {ret} {{ dispatch{id}(State{id}::F{i}({names})) }}\n"));
            loops.entry(id).or_default().push((
                format!("F{i}({})", types.join(", ")),
                format!("State{id}::F{i}({names}) => {{ return {expr}; }}"),
                ret.clone(),
            ));
        }
        for (id, members) in &loops {
            let variants: Vec<_> = members.iter().map(|m| m.0.clone()).collect();
            let arms: Vec<_> = members.iter().map(|m| m.1.clone()).collect();
            out.push_str(&format!(
                "enum State{id} {{ {} }}\nfn dispatch{id}(mut state: State{id}) -> {} {{ loop {{ match state {{ {} }} }} }}\n",
                variants.join(", "), members[0].2, arms.join(" ")
            ));
        }
        Ok(out)
    }
}

/// The host primitives over the shared tagged values of `specialise`.
pub mod tagged {
    use crate::check::Checker;
    use crate::linked::Function;
    use std::collections::HashMap;

    pub fn used(graph: &[Function]) -> bool {
        super::uses_host(graph)
    }
    /// withFiles around code lowered with v{slot} as the capability.
    pub fn lend(_name: &str, body: &str, tags: &HashMap<String, (usize, usize)>) -> String {
        let open = "files";
        format!(
            "(match zgrant::{open}() {{ Err(e) => zh_data({}usize, vec![zh_failed(e)]), Ok(()) => zh_data({}usize, vec![{body}]) }})",
            tags["Err"].0, tags["Ok"].0
        )
    }
    pub fn adapter(c: &Checker, tags: &HashMap<String, (usize, usize)>) -> String {
        let tag = |k: &str| tags[k].0;
        let errors: String = super::host_data(c, "HostError").iter().enumerate().map(|(i, (k, fields))| {
            let given = if *fields == 0 { "vec![]" } else { "vec![V::N(e.1)]" };
            format!("{i} => zh_data({}usize, {given}), ", tag(k))
        }).collect();
        let kinds: String = super::host_data(c, "Kind").iter().enumerate().map(|(i, (k, _))| format!("{i} => {}usize, ", tag(k))).collect();
        format!(
            "{host}\n{granted}\n\
            fn zh_data(tag: usize, fields: Vec<V>) -> V {{ V::D(tag, Arc::new(Fields(fields))) }}\n\
            fn zh_failed(e: zgrant::Failure) -> V {{ match e.0 {{ {errors}_ => zh_data({none}usize, vec![]) }} }}\n\
            fn zh_answer(r: Result<V, zgrant::Failure>) -> V {{ match r {{ Ok(v) => zh_data({ok}usize, vec![v]), Err(e) => zh_data({err}usize, vec![zh_failed(e)]) }} }}\n\
            fn zh_output(p: V) -> bool {{ matches!(p, V::D({output}usize, _)) }}\n\
            fn zh_kind(k: usize) -> V {{ zh_data(match k {{ {kinds}_ => {other}usize }}, vec![]) }}\n\
            fn zh_readFile(_: V, p: V, path: V, most: V) -> V {{ zh_answer(zgrant::read(zh_output(p), path.text(), most.nat()).map(|t| V::T(t))) }}\n\
            fn zh_writeFile(_: V, path: V, text: V) -> V {{ zh_answer(zgrant::write(path.text(), text.text()).map(|_| V::U)) }}\n\
            fn zh_listFolder(_: V, p: V, path: V) -> V {{ zh_answer(zgrant::list(zh_output(p), path.text()).map(|found| {{\n\
                let mut all = zh_data({no_entries}usize, vec![]);\n\
                for (name, kind) in found.into_iter().rev() {{ all = zh_data({entry}usize, vec![V::T(name), zh_kind(kind), all]); }}\n\
                all }})) }}\n\
            ",
            host = super::HOST, granted = super::GRANTED, none = tag("NotGranted"), ok = tag("Ok"), err = tag("Err"),
            output = tag("Output"), other = tag("OtherKind"), no_entries = tag("NoEntries"), entry = tag("Entry"),
        )
    }
}
