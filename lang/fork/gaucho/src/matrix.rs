// Pattern usefulness and missing witnesses (Maranget, "Warnings for pattern matching") on resolved patterns.
// Names are bound before this pass, so a variable or `x@p` reaches here as its plain pattern: a variable is
// a wildcard. Constructors are IDs into the caller's table; each knows its type and field count, and each
// type lists its constructors in declaration order, which is the order witnesses are tried in.

pub struct Ctor {
    pub ty: usize,
    pub arity: usize,
}

pub struct Sigs {
    pub ctors: Vec<Ctor>,
    // type -> its constructors in declaration order
    pub types: Vec<Vec<usize>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    Nat(u64),
    Text(String),
}

#[derive(Clone)]
pub enum Pat {
    Wild,
    Con(usize, Vec<Pat>),
    Lit(Lit),
    Or(Vec<Pat>),
    // A name for the value the one inner pattern matches; a variable is As(x, [Wild]). Names are resolved IDs.
    As(usize, Vec<Pat>),
}

pub struct Row {
    pub pats: Vec<Pat>,
    // A guarded row can be unreachable, but never counts as covering what it matches.
    pub guarded: bool,
}

#[derive(Clone)]
pub enum MatchError {
    UnknownConstructor(usize),
    Arity { ctor: usize, have: usize, want: usize },
    // One column holds constructors of two types, or constructors and literals.
    Mixed,
    Unreachable(usize),
    DeadAlternative { row: usize, column: usize, alt: usize },
    Missing(Vec<Pat>),
}

type M<T> = Result<T, MatchError>;

impl Sigs {
    fn ctor(&self, c: usize) -> M<&Ctor> {
        if c < self.ctors.len() {
            Ok(&self.ctors[c])
        } else {
            Err(MatchError::UnknownConstructor(c))
        }
    }
}

fn join(a: Vec<Pat>, b: &[Pat]) -> Vec<Pat> {
    let mut out = a;
    for p in b {
        out.push(p.clone());
    }
    out
}

fn wilds(n: usize) -> Vec<Pat> {
    let mut out = Vec::new();
    for _ in 0..n {
        out.push(Pat::Wild);
    }
    out
}

// Rows whose first pattern is an alternative become one row per alternative, recursively.
fn expand(rows: &[Vec<Pat>]) -> Vec<Vec<Pat>> {
    let mut out = Vec::new();
    for r in rows {
        if let Some(Pat::Or(alts)) = r.first() {
            let mut more = Vec::new();
            for a in alts {
                more.push(join(vec![a.clone()], &r[1..]));
            }
            for x in expand(&more) {
                out.push(x);
            }
        } else {
            out.push(r.clone());
        }
    }
    out
}

#[derive(Clone, PartialEq)]
enum Key {
    Con(usize),
    Lit(Lit),
}

fn specialise(sigs: &Sigs, rows: &[Vec<Pat>], key: &Key, arity: usize) -> M<Vec<Vec<Pat>>> {
    let mut out = Vec::new();
    for r in expand(rows) {
        match &r[0] {
            Pat::Wild => out.push(join(wilds(arity), &r[1..])),
            Pat::Con(c, fields) => {
                let want = sigs.ctor(*c)?.arity;
                if fields.len() != want {
                    return Err(MatchError::Arity { ctor: *c, have: fields.len(), want });
                }
                if *key == Key::Con(*c) {
                    out.push(join(fields.clone(), &r[1..]));
                }
            }
            Pat::Lit(v) => {
                if *key == Key::Lit(v.clone()) {
                    out.push(r[1..].to_vec());
                }
            }
            Pat::Or(_) | Pat::As(..) => {}
        }
    }
    Ok(out)
}

fn default_rows(rows: &[Vec<Pat>]) -> Vec<Vec<Pat>> {
    let mut out = Vec::new();
    for r in expand(rows) {
        if matches!(r[0], Pat::Wild) {
            out.push(r[1..].to_vec());
        }
    }
    out
}

// The constructors and literals heading the first column, each once, in order of appearance.
fn heads(sigs: &Sigs, rows: &[Vec<Pat>]) -> M<(Vec<usize>, Vec<Lit>)> {
    let mut cons: Vec<usize> = Vec::new();
    let mut lits: Vec<Lit> = Vec::new();
    for r in expand(rows) {
        match &r[0] {
            Pat::Con(c, _) => {
                let ty = sigs.ctor(*c)?.ty;
                if !lits.is_empty() || (!cons.is_empty() && sigs.ctors[cons[0]].ty != ty) {
                    return Err(MatchError::Mixed);
                }
                if !cons.contains(c) {
                    cons.push(*c);
                }
            }
            Pat::Lit(v) => {
                let nat = matches!(v, Lit::Nat(_));
                if !cons.is_empty() || lits.iter().any(|l| matches!(l, Lit::Nat(_)) != nat) {
                    return Err(MatchError::Mixed);
                }
                if !lits.contains(v) {
                    lits.push(v.clone());
                }
            }
            _ => {}
        }
    }
    Ok((cons, lits))
}

// The smallest number, or the shortest text of question marks, no row names.
fn missing_literal(values: &[Lit]) -> Lit {
    if let Some(Lit::Text(_)) = values.first() {
        let mut s = String::new();
        while values.contains(&Lit::Text(s.clone())) {
            s.push('?');
        }
        return Lit::Text(s);
    }
    let mut n = 0u64;
    while values.contains(&Lit::Nat(n)) {
        n += 1;
    }
    Lit::Nat(n)
}

/// Values q matches and no row does, as patterns (wildcards stand for any value), or None when every value
/// q matches is taken already.
pub fn useful(sigs: &Sigs, rows: &[Vec<Pat>], q: &[Pat]) -> M<Option<Vec<Pat>>> {
    let rows: Vec<Vec<Pat>> = rows.iter().map(|r| r.iter().map(plain).collect()).collect();
    let q: Vec<Pat> = q.iter().map(plain).collect();
    usefulness(sigs, &rows, &q)
}

/// The pattern with every name dropped: usefulness does not depend on names.
pub fn plain(p: &Pat) -> Pat {
    match p {
        Pat::As(_, inner) => plain(&inner[0]),
        Pat::Con(c, qs) => Pat::Con(*c, qs.iter().map(plain).collect()),
        Pat::Or(qs) => Pat::Or(qs.iter().map(plain).collect()),
        other => other.clone(),
    }
}

fn usefulness(sigs: &Sigs, rows: &[Vec<Pat>], q: &[Pat]) -> M<Option<Vec<Pat>>> {
    if q.is_empty() {
        return Ok(if rows.is_empty() { Some(Vec::new()) } else { None });
    }
    let rest = &q[1..];
    match &q[0] {
        Pat::Or(alts) => {
            for a in alts {
                if let Some(w) = usefulness(sigs, rows, &join(vec![a.clone()], rest))? {
                    return Ok(Some(w));
                }
            }
            Ok(None)
        }
        Pat::Con(c, fields) => {
            let want = sigs.ctor(*c)?.arity;
            if fields.len() != want {
                return Err(MatchError::Arity { ctor: *c, have: fields.len(), want });
            }
            let inner = specialise(sigs, rows, &Key::Con(*c), want)?;
            Ok(usefulness(sigs, &inner, &join(fields.clone(), rest))?.map(|w| rebuild(*c, want, w)))
        }
        Pat::Lit(v) => {
            let inner = specialise(sigs, rows, &Key::Lit(v.clone()), 0)?;
            Ok(usefulness(sigs, &inner, rest)?.map(|w| join(vec![Pat::Lit(v.clone())], &w)))
        }
        Pat::As(..) | Pat::Wild => {
            let (cons, lits) = heads(sigs, rows)?;
            if let Some(first) = cons.first() {
                let all = &sigs.types[sigs.ctors[*first].ty];
                if all.iter().all(|c| cons.contains(c)) {
                    // Every constructor of the type is named: the wildcard is useful if one of them is.
                    for c in all {
                        let a = sigs.ctors[*c].arity;
                        let inner = specialise(sigs, rows, &Key::Con(*c), a)?;
                        if let Some(w) = usefulness(sigs, &inner, &join(wilds(a), rest))? {
                            return Ok(Some(rebuild(*c, a, w)));
                        }
                    }
                    return Ok(None);
                }
                let w = match usefulness(sigs, &default_rows(rows), rest)? {
                    None => return Ok(None),
                    Some(w) => w,
                };
                let mut absent = all[0];
                for c in all {
                    if !cons.contains(c) {
                        absent = *c;
                        break;
                    }
                }
                let a = sigs.ctors[absent].arity;
                return Ok(Some(join(vec![Pat::Con(absent, wilds(a))], &w)));
            }
            let w = match usefulness(sigs, &default_rows(rows), rest)? {
                None => return Ok(None),
                Some(w) => w,
            };
            if lits.is_empty() {
                Ok(Some(join(vec![Pat::Wild], &w)))
            } else {
                Ok(Some(join(vec![Pat::Lit(missing_literal(&lits))], &w)))
            }
        }
    }
}

fn rebuild(c: usize, arity: usize, w: Vec<Pat>) -> Vec<Pat> {
    join(vec![Pat::Con(c, w[..arity].to_vec())], &w[arity..])
}

/// Refuses, in source order, the first arm that can never run or alternative an earlier pattern takes, then
/// a missing case with an example of it. `width` is the number of scrutinees, needed when no row counts.
pub fn check(sigs: &Sigs, rows: &[Row], width: usize) -> M<()> {
    let mut seen: Vec<Vec<Pat>> = Vec::new();
    let rows: Vec<Row> = rows.iter().map(|r| Row { pats: r.pats.iter().map(plain).collect(), guarded: r.guarded }).collect();
    for (i, row) in rows.iter().enumerate() {
        if useful(sigs, &seen, &row.pats)?.is_none() {
            return Err(MatchError::Unreachable(i));
        }
        for (col, p) in row.pats.iter().enumerate() {
            if let Pat::Or(alts) = p {
                let mut before = seen.clone();
                for (k, a) in alts.iter().enumerate() {
                    let mut probe = wilds(col);
                    probe.push(a.clone());
                    let probe = join(probe, &wilds(row.pats.len() - col - 1));
                    if useful(sigs, &before, &probe)?.is_none() {
                        return Err(MatchError::DeadAlternative { row: i, column: col, alt: k });
                    }
                    before.push(probe);
                }
            }
        }
        if !row.guarded {
            seen.push(row.pats.clone());
        }
    }
    match useful(sigs, &seen, &wilds(width))? {
        Some(w) => Err(MatchError::Missing(w)),
        None => Ok(()),
    }
}

/// Structural equality of patterns; alternatives compare in order.
pub fn same(a: &Pat, b: &Pat) -> bool {
    match (a, b) {
        (Pat::Wild, Pat::Wild) => true,
        (Pat::Lit(x), Pat::Lit(y)) => x == y,
        (Pat::Con(c, ps), Pat::Con(d, qs)) => c == d && all_same(ps, qs),
        (Pat::Or(ps), Pat::Or(qs)) => all_same(ps, qs),
        (Pat::As(x, ps), Pat::As(y, qs)) => x == y && all_same(ps, qs),
        _ => false,
    }
}

fn all_same(ps: &[Pat], qs: &[Pat]) -> bool {
    ps.len() == qs.len() && ps.iter().zip(qs.iter()).all(|(p, q)| same(p, q))
}

fn matches(p: &Pat, v: &Pat) -> bool {
    match (p, v) {
        (Pat::Wild, _) => true,
        (Pat::Or(alts), _) => alts.iter().any(|a| matches(a, v)),
        (Pat::As(_, inner), _) => matches(&inner[0], v),
        (Pat::Con(c, ps), Pat::Con(d, vs)) => c == d && ps.len() == vs.len() && ps.iter().zip(vs.iter()).all(|(p, v)| matches(p, v)),
        (Pat::Lit(a), Pat::Lit(b)) => a == b,
        _ => false,
    }
}

/// The arm a value runs: the first whose patterns match and whose guard, if any, holds. `guards[i]` is what
/// row i's guard gives for this value. A checked match always selects one.
pub fn select(rows: &[Row], values: &[Pat], guards: &[bool]) -> Option<usize> {
    for (i, row) in rows.iter().enumerate() {
        let hit = row.pats.len() == values.len() && row.pats.iter().zip(values.iter()).all(|(p, v)| matches(p, v));
        if hit && (!row.guarded || guards[i]) {
            return Some(i);
        }
    }
    None
}

// ---------------------------------------------------------------- decision trees
// A checked match becomes a tree whose every path tests each scrutinee and each sub-value at most once. An
// occurrence names a sub-value: the scrutinee's column, then the field taken at each constructor below it.
// Alternatives expand into one matrix row each that keep their arm's number, so they share one body; a
// guarded arm whose guard fails continues with the arms after it, already knowing what was tested.

#[derive(Clone, PartialEq)]
pub enum Test {
    Con(usize),
    Lit(Lit),
}

pub enum Node {
    // No arm takes the value; a checked match never reaches it.
    Fail,
    // Run arm `row` with each name bound to its occurrence. A guarded arm goes to `next` when its guard fails.
    Arm { row: usize, binds: Vec<(usize, Vec<usize>)>, guarded: bool, next: usize },
    // Look at one occurrence once and follow the case it fits, else `default`.
    Switch { at: Vec<usize>, cases: Vec<(Test, usize)>, default: Option<usize> },
}

pub struct Decision {
    pub nodes: Vec<Node>,
    pub root: usize,
}

#[derive(Clone)]
struct Line {
    pats: Vec<Pat>,
    row: usize,
    guarded: bool,
    binds: Vec<(usize, Vec<usize>)>,
}

fn sub(at: &[usize], k: usize) -> Vec<usize> {
    let mut o = at.to_vec();
    o.push(k);
    o
}

// Names at the top of each column are bound to that column's occurrence, then forgotten.
fn peel(line: &mut Line, occs: &[Vec<usize>]) {
    for i in 0..line.pats.len() {
        loop {
            let next = match &line.pats[i] {
                Pat::As(x, inner) => {
                    line.binds.push((*x, occs[i].clone()));
                    inner[0].clone()
                }
                _ => break,
            };
            line.pats[i] = next;
        }
    }
}

// Alternatives in column i become one line each, keeping the arm and what it bound so far.
fn expand_at(lines: &[Line], i: usize, occs: &[Vec<usize>]) -> Vec<Line> {
    let mut out = Vec::new();
    for l in lines {
        if let Pat::Or(alts) = &l.pats[i] {
            let mut more = Vec::new();
            for a in alts {
                let mut m = l.clone();
                m.pats[i] = a.clone();
                peel(&mut m, occs);
                more.push(m);
            }
            for m in expand_at(&more, i, occs) {
                out.push(m);
            }
        } else {
            out.push(l.clone());
        }
    }
    out
}

struct Builder<'a> {
    sigs: &'a Sigs,
    nodes: Vec<Node>,
}

impl<'a> Builder<'a> {
    fn add(&mut self, n: Node) -> usize {
        self.nodes.push(n);
        self.nodes.len() - 1
    }

    fn tree(&mut self, occs: &[Vec<usize>], lines: Vec<Line>) -> M<usize> {
        let mut lines = lines;
        for l in lines.iter_mut() {
            peel(l, occs);
        }
        if lines.is_empty() {
            return Ok(self.add(Node::Fail));
        }
        let col = match lines[0].pats.iter().position(|p| !matches!(p, Pat::Wild)) {
            None => {
                let first = lines[0].clone();
                // Overlapping alternatives in one arm share a single guard.
                let next = if first.guarded {
                    let rest = lines.into_iter().filter(|l| l.row != first.row).collect();
                    self.tree(occs, rest)?
                } else { self.add(Node::Fail) };
                return Ok(self.add(Node::Arm { row: first.row, binds: first.binds, guarded: first.guarded, next }));
            }
            Some(c) => c,
        };
        // Strip aliases between nested alternatives as each one is exposed.
        let lines = expand_at(&lines, col, occs);
        if matches!(lines[0].pats[col], Pat::Wild) {
            return self.tree(occs, lines);
        }
        let at = occs[col].clone();
        let mut cons: Vec<usize> = Vec::new();
        let mut lits: Vec<Lit> = Vec::new();
        for l in &lines {
            match &l.pats[col] {
                Pat::Con(c, fields) => {
                    let want = self.sigs.ctor(*c)?.arity;
                    if fields.len() != want {
                        return Err(MatchError::Arity { ctor: *c, have: fields.len(), want });
                    }
                    if !cons.contains(c) {
                        cons.push(*c);
                    }
                }
                Pat::Lit(v) => {
                    if !lits.contains(v) {
                        lits.push(v.clone());
                    }
                }
                _ => {}
            }
        }
        if !cons.is_empty() && !lits.is_empty() {
            return Err(MatchError::Mixed);
        }
        let mut rest: Vec<Vec<usize>> = Vec::new();
        for (i, o) in occs.iter().enumerate() {
            if i != col {
                rest.push(o.clone());
            }
        }
        let without = |l: &Line| -> Vec<Pat> {
            let mut v = Vec::new();
            for (i, p) in l.pats.iter().enumerate() {
                if i != col {
                    v.push(p.clone());
                }
            }
            v
        };
        let mut cases = Vec::new();
        let mut complete = false;
        if let Some(first) = cons.first() {
            // Cases in declaration order, so the tree does not depend on the order arms were written.
            let all = self.sigs.types[self.sigs.ctors[*first].ty].clone();
            complete = all.iter().all(|c| cons.contains(c));
            for c in all {
                if !cons.contains(&c) {
                    continue;
                }
                let a = self.sigs.ctors[c].arity;
                let mut inner: Vec<Vec<usize>> = Vec::new();
                for k in 0..a {
                    inner.push(sub(&at, k));
                }
                for o in &rest {
                    inner.push(o.clone());
                }
                let mut next = Vec::new();
                for l in &lines {
                    let fields = match &l.pats[col] {
                        Pat::Con(d, fs) if *d == c => fs.clone(),
                        Pat::Wild => wilds(a),
                        _ => continue,
                    };
                    next.push(Line { pats: join(fields, &without(l)), row: l.row, guarded: l.guarded, binds: l.binds.clone() });
                }
                let t = self.tree(&inner, next)?;
                cases.push((Test::Con(c), t));
            }
        } else {
            for v in &lits {
                let mut next = Vec::new();
                for l in &lines {
                    match &l.pats[col] {
                        Pat::Lit(w) if w != v => continue,
                        Pat::Lit(_) | Pat::Wild => {}
                        _ => continue,
                    }
                    next.push(Line { pats: without(l), row: l.row, guarded: l.guarded, binds: l.binds.clone() });
                }
                let t = self.tree(&rest, next)?;
                cases.push((Test::Lit(v.clone()), t));
            }
        }
        let default = if complete {
            None
        } else {
            let mut next = Vec::new();
            for l in &lines {
                if matches!(l.pats[col], Pat::Wild) {
                    next.push(Line { pats: without(l), row: l.row, guarded: l.guarded, binds: l.binds.clone() });
                }
            }
            Some(self.tree(&rest, next)?)
        };
        Ok(self.add(Node::Switch { at, cases, default }))
    }
}

/// The decision tree of rows already accepted by `check`. Each scrutinee is column i, occurrence [i].
pub fn compile(sigs: &Sigs, rows: &[Row]) -> M<Decision> {
    let width = rows.first().map(|r| r.pats.len()).unwrap_or(0);
    let mut occs = Vec::new();
    for i in 0..width {
        occs.push(vec![i]);
    }
    let mut lines = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        lines.push(Line { pats: r.pats.clone(), row: i, guarded: r.guarded, binds: Vec::new() });
    }
    let mut b = Builder { sigs, nodes: Vec::new() };
    let root = b.tree(&occs, lines)?;
    Ok(Decision { nodes: b.nodes, root })
}

/// What running a tree on values did, in order: the occurrences it looked at, the guards it asked, the arm.
pub enum Step {
    Look(Vec<usize>),
    Guard(usize),
    Body(usize),
}

pub fn value_at<'v>(values: &'v [Pat], at: &[usize]) -> Option<&'v Pat> {
    let mut v = values.get(at[0])?;
    for k in &at[1..] {
        v = match v {
            Pat::Con(_, fs) => fs.get(*k)?,
            _ => return None,
        };
    }
    Some(v)
}

/// Runs the tree on concrete values. `guards[i]` is what arm i's guard gives for them. Returns the arm, its
/// bindings as values, and every step taken.
pub fn run(d: &Decision, values: &[Pat], guards: &[bool]) -> (Option<(usize, Vec<(usize, Pat)>)>, Vec<Step>) {
    let mut steps = Vec::new();
    let mut n = d.root;
    loop {
        match &d.nodes[n] {
            Node::Fail => return (None, steps),
            Node::Arm { row, binds, guarded, next } => {
                if *guarded {
                    steps.push(Step::Guard(*row));
                    if !guards[*row] {
                        n = *next;
                        continue;
                    }
                }
                steps.push(Step::Body(*row));
                let mut bound = Vec::new();
                for (x, at) in binds {
                    if let Some(v) = value_at(values, at) {
                        bound.push((*x, v.clone()));
                    }
                }
                return (Some((*row, bound)), steps);
            }
            Node::Switch { at, cases, default } => {
                steps.push(Step::Look(at.clone()));
                let v = value_at(values, at);
                let mut go = *default;
                for (t, to) in cases {
                    let hit = match (t, v) {
                        (Test::Con(c), Some(Pat::Con(d, _))) => c == d,
                        (Test::Lit(a), Some(Pat::Lit(b))) => a == b,
                        _ => false,
                    };
                    if hit {
                        go = Some(*to);
                        break;
                    }
                }
                match go {
                    Some(to) => n = to,
                    None => return (None, steps),
                }
            }
        }
    }
}
