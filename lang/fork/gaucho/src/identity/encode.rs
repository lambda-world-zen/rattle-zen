// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Canonical bytes of a checked, linked Gaucho definition: binders by slot, types by checker scheme with
//! rigid variables numbered by first use, abilities sorted, class evidence by resolved instance, data
//! types by their canonical data hash and constructors by position, recursion groups hashed together and
//! every dependency by its SHA-256 identity. Names never enter the bytes.
//! Ported from tools/gaucho-identity (T422, T424, T451, T455, T461).

use crate::bindings::Ref;
use crate::check::{CDecl, Checker, Target, Unit, View, C};
use crate::linked::Function;
use crate::syntax::TySyn;
use std::cell::RefCell;
use std::collections::HashMap;

// Recursion groups (v3). The reachable call graph is cut into strongly connected components,
// dependencies first. A group is encoded once: its members in a canonical order, each call inside
// the group as the callee's position, each call outside it as the callee's identity (the SHA-256
// of its group's bytes and its position there). A definition's identity is its group's bytes and
// its position. The order is found without names: members are ranked by their own encoding with
// calls inside the group written as the callee's rank, refined until the ranks settle; members still
// tied are tried in every order and the smallest group bytes win. A member that can sit at several
// positions of that smallest encoding is interchangeable with another and takes the first of them.
struct Group {
    rank: HashMap<usize, usize>,
    placeholder: bool,
    done: HashMap<usize, ([u8; 32], usize)>,
}

thread_local! {
    static GROUP: RefCell<Option<Group>> = RefCell::new(None);
    static DATA: RefCell<Data> = RefCell::new(Data::default());
}

// Data types (T461). A user data type is its canonical data hash: SHA-256 of the gaucho-data-v1
// encoding of tools/gaucho-data-id, rooted at that type (positions and parameter slots, no names).
// A constructor, in an expression or a pattern, is its declaring type's hash and its zero-based
// position. So renaming or reordering data declarations keeps every user's identity; swapping two
// constructors with identical fields leaves the type's hash but moves each use to the other position;
// a changed field changes the type's hash and with it every function that names the type or a
// constructor, and through dependency hashes every caller.
#[derive(Default)]
struct Data {
    types: HashMap<String, [u8; 32]>,
    ctors: HashMap<String, ([u8; 32], usize)>,
}

fn data_type(name: &str) -> Option<[u8; 32]> {
    DATA.with(|d| d.borrow().types.get(name).copied())
}

fn data_ctor(name: &str) -> Result<([u8; 32], usize), String> {
    DATA.with(|d| d.borrow().ctors.get(name).copied()).ok_or_else(|| format!("unknown constructor {name}"))
}

/// Types the compiler itself defines, named rather than hashed.
const PRIMITIVE: [&str; 16] =
    ["Nat", "Unit", "Bool", "Text", "Io", "Fiber", "Promise", "Shared", "U8", "U32", "U64", "I64", "Bytes", "Array", "Set", "Map"];

/// Functions the compiler itself defines, beside print: showNat, the Io functions, and the fixed-width number,
/// bytes, text and collection primitives the checker knows. Grants and capability reads are not here: what
/// they may touch is the receiver's to decide, not a pure meaning both peers share.
fn is_primitive(name: &str) -> bool {
    const IO: [&str; 19] = ["showNat", "ioPure", "ioBind", "ioBoth", "ioRace", "ioTimeout", "ioSleep", "ioGuarantee",
        "ioNever", "ioStart", "ioJoin", "ioCancel", "ioPrint", "ioRun",
        "ioPromise", "ioFill", "ioAwait", "ioShared", "ioChange"];
    IO.contains(&name)
        || crate::check::fixed_prim_names().iter().any(|n| n == name)
        || crate::check::std_prim_list().iter().any(|l| l.split(" : ").next() == Some(name))
}

/// The gaucho-data-v1 bytes of tools/gaucho-data-id for the data type `root`, over a whole program's
/// declarations: types numbered by first reference from the root, constructors and fields by position,
/// type parameters by slot, other names as primitives, abilities sorted.
pub fn data_bytes(u: &Unit, root: &str) -> Result<Vec<u8>, String> {
    let decls: HashMap<&str, usize> = u
        .decls
        .iter()
        .enumerate()
        .filter_map(|(i, d)| match d {
            CDecl::Data(n, ..) => Some((n.as_str(), i)),
            _ => None,
        })
        .collect();
    let mut out = b"gaucho-data-v1\0".to_vec();
    let num = |out: &mut Vec<u8>, n: usize| out.extend((n as u64).to_be_bytes());
    let mut order = vec![*decls.get(root).ok_or("unknown data root")?];
    let mut slots: HashMap<usize, usize> = HashMap::from([(order[0], 0)]);
    num(&mut out, 0);
    fn field(u: &Unit, decls: &HashMap<&str, usize>, params: &[String], at: usize, out: &mut Vec<u8>, order: &mut Vec<usize>, slots: &mut HashMap<usize, usize>) -> Result<(), String> {
        let num = |out: &mut Vec<u8>, n: usize| out.extend((n as u64).to_be_bytes());
        match &u.src.types[at].0 {
            TySyn::Var(v) => {
                out.push(b'v');
                num(out, params.iter().position(|x| x == v).ok_or("unbound parameter")?);
            }
            TySyn::Con(n) => match decls.get(n.as_str()) {
                Some(&i) => {
                    out.push(b'd');
                    let slot = *slots.entry(i).or_insert_with(|| {
                        order.push(i);
                        order.len() - 1
                    });
                    num(out, slot);
                }
                None => {
                    out.push(b'p');
                    num(out, n.len());
                    out.extend(n.as_bytes());
                }
            },
            TySyn::App(f, a) => {
                out.push(b'a');
                field(u, decls, params, *f, out, order, slots)?;
                field(u, decls, params, *a, out, order, slots)?;
            }
            TySyn::Fun(a, b, abilities) => {
                out.push(b'f');
                let mut names: Vec<_> = abilities.iter().flat_map(|s| s.split(", ")).collect();
                names.sort_unstable();
                num(out, names.len());
                for n in names {
                    num(out, n.len());
                    out.extend(n.as_bytes());
                }
                field(u, decls, params, *a, out, order, slots)?;
                field(u, decls, params, *b, out, order, slots)?;
            }
        }
        Ok(())
    }
    // The root's slot number was written first, as gaucho-data-id's reference does.
    let mut next = 0;
    while next < order.len() {
        let CDecl::Data(_, params, ctors, _) = &u.decls[order[next]] else { return Err("invalid data reference".into()) };
        num(&mut out, params.len());
        num(&mut out, ctors.len());
        for c in ctors {
            num(&mut out, c.fields.len());
            for &f in &c.fields {
                field(u, &decls, params, f, &mut out, &mut order, &mut slots)?;
            }
        }
        next += 1;
    }
    Ok(out)
}

fn load_data(u: &Unit) -> Result<(), String> {
    let mut d = Data::default();
    for decl in &u.decls {
        if let CDecl::Data(name, _, ctors, _) = decl {
            let h = sha256(&data_bytes(u, name)?)?;
            d.types.insert(name.clone(), h);
            for (i, c) in ctors.iter().enumerate() {
                if d.ctors.insert(c.name.clone(), (h, i)).is_some() {
                    return Err(format!("ambiguous constructor {}", c.name));
                }
            }
        }
    }
    DATA.with(|x| *x.borrow_mut() = d);
    Ok(())
}

// Prefix trees with explicit tags, 64-bit big endian numbers and counted strings.
// Each root gets its own breadth-first numbering in expression traversal order.
// No source names, file positions, hash iteration order or arena indices escape.
// Classes and instances get their own first-reference numbering. An instance is its class and the
// builtin head type; a class is its parameter count, superclasses and member signatures. Method
// calls, superclass projections and dictionary arguments are already resolved by linking, so they
// appear only as references to the chosen instance's checked member body.
struct Encoder {
    bytes: Vec<u8>,
    order: Vec<usize>,
    ids: Vec<Option<usize>>,
    instances: Vec<usize>,
    classes: Vec<String>,
}

impl Encoder {
    fn num(&mut self, n: usize) {
        self.bytes.extend((n as u64).to_be_bytes());
    }

    fn string(&mut self, s: &str) {
        self.num(s.len());
        self.bytes.extend(s.as_bytes());
    }

    fn reference(&mut self, index: usize) -> Result<(), String> {
        let grouped = GROUP.with(|g| {
            g.borrow().as_ref().map(|g| match g.rank.get(&index) {
                Some(&r) => Ok((if g.placeholder { b'Q' } else { b'g' }, None, r)),
                None => match g.done.get(&index) {
                    Some(&(h, pos)) => Ok((b'H', Some(h), pos)),
                    None => Err("dependency not yet identified".to_string()),
                },
            })
        });
        if let Some(r) = grouped {
            let (tag, hash, n) = r?;
            self.bytes.push(tag);
            if let Some(h) = hash {
                self.bytes.extend(h);
            }
            self.num(n);
            return Ok(());
        }
        let entry = self.ids.get_mut(index).ok_or("invalid graph edge")?;
        let id = *entry.get_or_insert_with(|| {
            self.order.push(index);
            self.order.len() - 1
        });
        self.num(id);
        Ok(())
    }

    fn ctor(&mut self, name: &str) -> Result<(), String> {
        let (h, ordinal) = data_ctor(name)?;
        self.bytes.extend(h);
        self.num(ordinal);
        Ok(())
    }

    fn instance(&mut self, id: usize) {
        let n = match self.instances.iter().position(|&x| x == id) {
            Some(n) => n,
            None => {
                self.instances.push(id);
                self.instances.len() - 1
            }
        };
        self.num(n);
    }

    fn class(&mut self, name: &str) {
        let n = match self.classes.iter().position(|x| x == name) {
            Some(n) => n,
            None => {
                self.classes.push(name.to_string());
                self.classes.len() - 1
            }
        };
        self.num(n);
    }

    /// Constraints then type, type variables numbered by first occurrence (class parameters first).
    fn scheme(&mut self, u: &Unit, s: &crate::syntax::Scheme, vars: &mut Vec<String>) -> Result<(), String> {
        self.num(s.given.len());
        for g in &s.given {
            self.class(&g.class);
            self.num(g.args.len());
            for &a in &g.args {
                self.signature(u, a, vars)?;
            }
        }
        self.signature(u, s.ty, vars)
    }

    fn signature(&mut self, u: &Unit, at: usize, vars: &mut Vec<String>) -> Result<(), String> {
        match &u.src.types[at].0 {
            TySyn::Con(n) if PRIMITIVE.contains(&n.as_str()) => {
                self.bytes.push(b'T');
                self.string(n);
            }
            TySyn::Con(n) if data_type(n).is_some() => {
                self.bytes.push(b'W');
                self.bytes.extend(data_type(n).unwrap());
            }
            TySyn::Var(v) => {
                self.bytes.push(b'V');
                let n = vars.iter().position(|x| x == v).unwrap_or_else(|| {
                    vars.push(v.clone());
                    vars.len() - 1
                });
                self.num(n);
            }
            TySyn::App(f, a) => {
                self.bytes.push(b'Y');
                self.signature(u, *f, vars)?;
                self.signature(u, *a, vars)?;
            }
            TySyn::Fun(a, b, effects) => {
                self.bytes.push(b'F');
                let mut names: Vec<_> = effects
                    .iter()
                    .flat_map(|s| s.split(',').map(str::trim))
                    .collect();
                names.sort_unstable();
                self.num(names.len());
                for name in names {
                    self.string(name);
                }
                self.signature(u, *a, vars)?;
                self.signature(u, *b, vars)?;
            }
            _ => return Err("unsupported type".into()),
        }
        Ok(())
    }

    /// A checked scheme: constraints then type, rigid variables numbered by first occurrence. Each arrow
    /// carries the sorted union of the abilities the checker settled (Console) and any others a written
    /// signature names at that arrow, so an inferred definition and its written twin encode alike.
    fn view_scheme(&mut self, given: &[(String, Vec<View>)], ty: &View, written: Option<(&Unit, usize)>) -> Result<(), String> {
        let mut vars = Vec::new();
        self.num(given.len());
        for (class, args) in given {
            self.class(class);
            self.num(args.len());
            for a in args {
                self.view(a, None, &mut vars)?;
            }
        }
        self.view(ty, written, &mut vars)
    }

    fn view(&mut self, t: &View, written: Option<(&Unit, usize)>, vars: &mut Vec<usize>) -> Result<(), String> {
        let syn = written.map(|(u, at)| (u, &u.src.types[at].0));
        match t {
            View::Con(n) if PRIMITIVE.contains(&n.as_str()) => {
                self.bytes.push(b'T');
                self.string(n);
            }
            View::Con(n) => {
                self.bytes.push(b'W');
                self.bytes.extend(data_type(n).ok_or_else(|| format!("unknown type {n}"))?);
            }
            View::Rigid(r) => {
                self.bytes.push(b'V');
                let n = vars.iter().position(|x| x == r).unwrap_or_else(|| {
                    vars.push(*r);
                    vars.len() - 1
                });
                self.num(n);
            }
            View::App(f, a) => {
                let (sf, sa) = match syn {
                    Some((u, TySyn::App(f, a))) => (Some((u, *f)), Some((u, *a))),
                    Some(_) => return Err("written signature and checked type disagree".into()),
                    None => (None, None),
                };
                self.bytes.push(b'Y');
                self.view(f, sf, vars)?;
                self.view(a, sa, vars)?;
            }
            View::Fun(a, b, labels) => {
                let mut names: Vec<String> = labels.clone();
                let (sa, sb) = match syn {
                    Some((u, TySyn::Fun(a, b, effects))) => {
                        for n in effects.iter().flat_map(|s| s.split(',').map(str::trim)) {
                            if !n.is_empty() && !names.iter().any(|x| x == n) {
                                names.push(n.to_string());
                            }
                        }
                        (Some((u, *a)), Some((u, *b)))
                    }
                    Some(_) => return Err("written signature and checked type disagree".into()),
                    None => (None, None),
                };
                names.sort_unstable();
                self.bytes.push(b'F');
                self.num(names.len());
                for name in &names {
                    self.string(name);
                }
                self.view(a, sa, vars)?;
                self.view(b, sb, vars)?;
            }
        }
        Ok(())
    }

    fn expr(&mut self, u: &Unit, f: &Function, i: usize) -> Result<(), String> {
        match &u.core[i].0 {
            C::Nat(n) => {
                self.bytes.push(b'N');
                self.bytes.extend(n.to_be_bytes());
            }
            C::Bool(b) => self.bytes.extend([b'B', *b as u8]),
            C::Unit => self.bytes.push(b'U'),
            C::Text(t) => {
                self.bytes.push(b't');
                self.string(t);
            }
            C::Con(name) => {
                self.bytes.push(b'c');
                self.ctor(name)?;
            }
            C::Match(scrut, arms) => {
                self.bytes.push(b'm');
                self.num(arms.len());
                self.expr(u, f, *scrut)?;
                let slots = f.body.arms.get(&i).ok_or("match without binders")?;
                for ((pat, body), binds) in arms.iter().zip(slots) {
                    match pat {
                        crate::check::FlatPat::Var(..) => self.bytes.push(b'v'),
                        crate::check::FlatPat::Con(name, ..) => {
                            self.bytes.push(b'p');
                            self.ctor(name)?;
                        }
                    }
                    // Each bound field as its slot plus one, `_` as zero.
                    self.num(binds.len());
                    for b in binds {
                        self.num(b.map_or(0, |s| s + 1));
                    }
                    self.expr(u, f, *body)?;
                }
            }
            C::Var(_) => match &f.body.refs[&i] {
                Ref::Local(slot) => {
                    self.bytes.push(b'L');
                    self.num(*slot);
                }
                Ref::Global(name) => {
                    if let Some(&target) = f.functions.get(&i) {
                        self.bytes.push(b'G');
                        self.reference(target)?;
                    } else if DATA.with(|d| d.borrow().ctors.contains_key(name)) {
                        self.bytes.push(b'c');
                        self.ctor(name)?;
                    } else if name == "print" {
                        self.bytes.push(b'P');
                    } else if is_primitive(name) {
                        // Named, not hashed: its meaning is the compiler's, which each peer has itself. Its
                        // own byte: Q marks a recursion group member while the group is being ordered.
                        self.bytes.push(b'B');
                        self.string(name);
                    } else {
                        return Err(format!("unsupported primitive {name}"));
                    }
                }
            },
            C::App(h, args) => {
                self.bytes.push(b'A');
                self.num(args.len());
                self.expr(u, f, *h)?;
                for &a in args {
                    self.expr(u, f, a)?;
                }
            }
            C::Lam(_, body) => {
                self.bytes.push(b'R');
                self.num(f.body.binds[&i]);
                self.expr(u, f, *body)?;
            }
            C::If(cond, yes, no) => {
                self.bytes.push(b'I');
                for &a in [cond, yes, no] {
                    self.expr(u, f, a)?;
                }
            }
            C::Let(_, a, b) | C::Op(_, a, b) | C::Seq(a, b) => {
                match &u.core[i].0 {
                    C::Let(..) => {
                        self.bytes.push(b'D');
                        self.num(f.body.binds[&i]);
                    }
                    C::Op(op, ..) => {
                        self.bytes.push(b'O');
                        self.string(op);
                    }
                    _ => self.bytes.push(b'S'),
                }
                self.expr(u, f, *a)?;
                self.expr(u, f, *b)?;
            }
        }
        Ok(())
    }
}

fn class_decl<'a>(u: &'a Unit, name: &str) -> Result<(&'a Vec<(String, usize)>, &'a Vec<String>, &'a Vec<crate::syntax::Method>), String> {
    u.decls
        .iter()
        .find_map(|d| match d {
            CDecl::Class(n, params, supers, methods, _) if n == name => Some((params, supers, methods)),
            _ => None,
        })
        .ok_or_else(|| format!("missing class {name}"))
}

type Schemes = Vec<(String, crate::check::SchemeView)>;

fn fresh(prefix: &[u8]) -> Encoder {
    Encoder { bytes: prefix.to_vec(), order: vec![], ids: vec![], instances: vec![], classes: vec![] }
}

fn node(e: &mut Encoder, c: &Checker, schemes: &Schemes, f: &Function) -> Result<(), String> {
    let u = &c.unit;
    match &f.target {
        Target::Def(name) => {
            let written = u.decls.iter().find_map(|d| match d {
                CDecl::Sig(n, s, _) if n == name => Some(s),
                _ => None,
            });
            let v = &schemes.iter().find(|x| &x.0 == name).ok_or("missing scheme")?.1;
            if v.inferred != written.is_none() {
                return Err(format!("{name}: signature and inference disagree"));
            }
            e.bytes.push(b'D');
            e.view_scheme(&v.given, &v.ty, written.map(|s| (u, s.ty)))?;
            e.num(f.dictionaries.len());
            for &d in &f.dictionaries {
                e.instance(d);
            }
        }
        Target::Method { instance, member } => {
            let (class, _) = c.instance_head(*instance);
            let (_, _, methods) = class_decl(u, class)?;
            let name = &c.member(*instance, *member).name;
            let slot = methods.iter().position(|m| &m.name == name).ok_or("member not in class")?;
            e.bytes.push(b'M');
            e.instance(*instance);
            e.num(slot);
        }
    }
    e.num(f.body.params.len());
    for &slot in &f.body.params {
        e.num(slot);
    }
    e.expr(u, f, f.root)
}

// Instances and classes the encoded members used, by first use.
fn tables(e: &mut Encoder, c: &Checker) -> Result<(), String> {
    let u = &c.unit;
    let mut pos = 0;
    while pos < e.instances.len() {
        let (class, head) = c.instance_head(e.instances[pos]);
        e.bytes.push(b'J');
        e.class(class);
        if let Some(h) = data_type(head) {
            // No string is u64::MAX bytes long, so this cannot be read as a builtin's name.
            e.num(usize::MAX);
            e.bytes.extend(h);
        } else if PRIMITIVE.contains(&head) {
            e.string(head);
        } else {
            return Err(format!("unknown instance head {head}"));
        }
        pos += 1;
    }
    let mut pos = 0;
    while pos < e.classes.len() {
        let name = e.classes[pos].clone();
        let (params, supers, methods) = class_decl(u, &name)?;
        e.bytes.push(b'K');
        e.num(params.len());
        e.num(supers.len());
        for s in supers {
            e.class(s);
        }
        e.num(methods.len());
        for m in methods {
            let mut vars: Vec<String> = params.iter().map(|p| p.0.clone()).collect();
            e.scheme(u, &m.scheme, &mut vars)?;
        }
        pos += 1;
    }
    Ok(())
}

fn sha256(bytes: &[u8]) -> Result<[u8; 32], String> {
    Ok(super::sha256::digest(bytes))
}

fn with_group<T>(g: Group, run: impl FnOnce() -> Result<T, String>) -> (Result<T, String>, Group) {
    GROUP.with(|x| *x.borrow_mut() = Some(g));
    let r = run();
    let g = GROUP.with(|x| x.borrow_mut().take()).expect("group context");
    (r, g)
}

// Strongly connected components of the graph reachable from root, dependencies first (Tarjan).
fn components(graph: &[Function], root: usize) -> Vec<Vec<usize>> {
    struct T<'a> {
        graph: &'a [Function],
        index: Vec<Option<usize>>,
        low: Vec<usize>,
        stack: Vec<usize>,
        on: Vec<bool>,
        next: usize,
        out: Vec<Vec<usize>>,
    }
    fn visit(t: &mut T, v: usize) {
        t.index[v] = Some(t.next);
        t.low[v] = t.next;
        t.next += 1;
        t.stack.push(v);
        t.on[v] = true;
        let mut edges: Vec<(usize, usize)> = t.graph[v].functions.iter().map(|(&k, &w)| (k, w)).collect();
        edges.sort();
        for (_, w) in edges {
            match t.index[w] {
                None => {
                    visit(t, w);
                    t.low[v] = t.low[v].min(t.low[w]);
                }
                Some(i) if t.on[w] => t.low[v] = t.low[v].min(i),
                _ => {}
            }
        }
        if Some(t.low[v]) == t.index[v] {
            let mut scc = vec![];
            loop {
                let w = t.stack.pop().unwrap();
                t.on[w] = false;
                scc.push(w);
                if w == v {
                    break;
                }
            }
            scc.sort();
            t.out.push(scc);
        }
    }
    let n = graph.len();
    let mut t = T { graph, index: vec![None; n], low: vec![0; n], stack: vec![], on: vec![false; n], next: 0, out: vec![] };
    visit(&mut t, root);
    t.out
}

fn group_bytes(c: &Checker, schemes: &Schemes, graph: &[Function], order: &[usize], done: &HashMap<usize, ([u8; 32], usize)>) -> Result<Vec<u8>, String> {
    let g = Group { rank: order.iter().enumerate().map(|(i, &m)| (m, i)).collect(), placeholder: false, done: done.clone() };
    with_group(g, || {
        let mut e = fresh(b"");
        e.num(order.len());
        for &m in order {
            node(&mut e, c, schemes, &graph[m])?;
        }
        tables(&mut e, c)?;
        Ok(e.bytes)
    })
    .0
}

fn permutations(items: &[usize]) -> Vec<Vec<usize>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut out = vec![];
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let x = rest.remove(i);
        for mut p in permutations(&rest) {
            p.insert(0, x);
            out.push(p);
        }
    }
    out
}

// Bytes of the group and each member's position in it.
fn identify_group(c: &Checker, schemes: &Schemes, graph: &[Function], members: &[usize], done: &HashMap<usize, ([u8; 32], usize)>) -> Result<(Vec<u8>, HashMap<usize, usize>), String> {
    let mut class: HashMap<usize, usize> = members.iter().map(|&m| (m, 0)).collect();
    let mut count = 1;
    loop {
        let g = Group { rank: class.clone(), placeholder: true, done: done.clone() };
        let (keys, _) = with_group(g, || {
            let mut keys = vec![];
            for &m in members {
                let mut e = fresh(b"");
                e.num(class[&m]);
                node(&mut e, c, schemes, &graph[m])?;
                tables(&mut e, c)?;
                keys.push((e.bytes, m));
            }
            Ok(keys)
        });
        let keys = keys?;
        let mut distinct: Vec<&Vec<u8>> = keys.iter().map(|k| &k.0).collect();
        distinct.sort();
        distinct.dedup();
        class = keys.iter().map(|(k, m)| (*m, distinct.binary_search(&k).unwrap())).collect();
        if distinct.len() == count {
            break;
        }
        count = distinct.len();
    }
    let mut ties: Vec<Vec<usize>> = vec![vec![]; count];
    for &m in members {
        ties[class[&m]].push(m);
    }
    let mut orders: Vec<Vec<usize>> = vec![vec![]];
    for tie in &ties {
        let perms = permutations(tie);
        if orders.len() * perms.len() > 5040 {
            return Err("recursion group too symmetric to order".into());
        }
        orders = orders.iter().flat_map(|o| perms.iter().map(move |p| [o.clone(), p.clone()].concat())).collect();
    }
    let mut best: Option<Vec<u8>> = None;
    let mut position: HashMap<usize, usize> = HashMap::new();
    for order in &orders {
        let bytes = group_bytes(c, schemes, graph, order, done)?;
        if best.as_ref().map_or(true, |b| bytes < *b) {
            best = Some(bytes.clone());
            position.clear();
        }
        if best.as_ref() == Some(&bytes) {
            for (i, &m) in order.iter().enumerate() {
                let p = position.entry(m).or_insert(i);
                *p = (*p).min(i);
            }
        }
    }
    Ok((best.ok_or("empty recursion group")?, position))
}

pub fn encode(c: &mut Checker, graph: &[Function], root: usize) -> Result<Vec<u8>, String> {
    let mut schemes = Vec::new();
    for f in graph {
        if let Target::Def(name) = &f.target {
            let v = c.scheme_view(name)?;
            schemes.push((name.clone(), v));
        }
    }
    let c: &Checker = c;
    load_data(&c.unit)?;
    let mut done: HashMap<usize, ([u8; 32], usize)> = HashMap::new();
    let mut root_group = None;
    for members in components(graph, root) {
        let (bytes, position) = identify_group(c, &schemes, graph, &members, &done)?;
        let hash = sha256(&bytes)?;
        for &m in &members {
            done.insert(m, (hash, position[&m]));
        }
        if members.contains(&root) {
            root_group = Some(bytes);
        }
    }
    let mut out = b"gaucho-generic-v3\0".to_vec();
    out.extend(root_group.ok_or("root not identified")?);
    out.extend((done[&root].1 as u64).to_be_bytes());
    Ok(out)
}
