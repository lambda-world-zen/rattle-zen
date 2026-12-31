// Handles belong to one inference context. Variables have identity independent
// of their names. Only variable links change during solving.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Ty(usize);

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Kind(usize);

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Row(usize);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InfiniteType,
    InfiniteKind,
    TypeMismatch,
    KindMismatch,
    AmbiguousKind,
    MissingConsole(usize),
    ImpureData(usize),
    UnknownLocal(usize),
}

#[derive(Clone, Copy)]
enum Node {
    Unknown,
    Star,
    Arrow(Kind, Kind),
    Named(usize),
    Apply(Ty, Ty),
    Function(Ty, Ty, Row),
    Pure,
    Console,
}

struct Entry {
    node: Node,
    kind: Kind,
    link: usize,
}

pub struct Infer {
    entries: Vec<Entry>,
    trail: Vec<usize>,
    calls: Vec<(Row, Row, usize)>,
    kept: Vec<(Ty, usize)>,
}

pub const TYPE: Kind = Kind(0);
pub const PURE: Row = Row(1);
pub const CONSOLE: Row = Row(2);

impl Infer {
    pub fn new() -> Infer {
        let mut s = Infer {
            entries: Vec::new(),
            trail: Vec::new(),
            calls: Vec::new(),
            kept: Vec::new(),
        };
        s.push(Node::Star, TYPE);
        s.push(Node::Pure, TYPE);
        s.push(Node::Console, TYPE);
        s
    }

    fn push(&mut self, node: Node, kind: Kind) -> usize {
        let link = self.entries.len();
        self.entries.push(Entry { node, kind, link });
        link
    }

    pub fn fresh_kind(&mut self) -> Kind {
        Kind(self.push(Node::Unknown, TYPE))
    }
    pub fn arrow(&mut self, a: Kind, b: Kind) -> Kind {
        Kind(self.push(Node::Arrow(a, b), TYPE))
    }
    pub fn fresh(&mut self, k: Kind) -> Ty {
        Ty(self.push(Node::Unknown, k))
    }
    pub fn row(&mut self) -> Row {
        Row(self.push(Node::Unknown, TYPE))
    }
    // The resolver supplies one symbol and declared kind per constructor or rigid binder.
    pub fn named(&mut self, symbol: usize, k: Kind) -> Ty {
        Ty(self.push(Node::Named(symbol), k))
    }

    fn root(&self, mut i: usize) -> usize {
        while self.entries[i].link != i {
            i = self.entries[i].link;
        }
        i
    }

    pub fn resolve(&self, t: Ty) -> Ty {
        Ty(self.root(t.0))
    }
    pub fn kind(&self, t: Ty) -> Kind {
        Kind(self.root(self.entries[t.0].kind.0))
    }
    pub fn parts(&self, t: Ty) -> Option<(Ty, Ty)> {
        match self.entries[self.root(t.0)].node {
            Node::Apply(a, b) => Some((self.resolve(a), self.resolve(b))),
            _ => None,
        }
    }
    pub fn function(&self, t: Ty) -> Option<(Ty, Ty, Row)> {
        match self.entries[self.root(t.0)].node {
            Node::Function(a, b, r) => {
                Some((self.resolve(a), self.resolve(b), Row(self.root(r.0))))
            }
            _ => None,
        }
    }
    pub fn symbol(&self, t: Ty) -> Option<usize> {
        match self.entries[self.root(t.0)].node {
            Node::Named(n) => Some(n),
            _ => None,
        }
    }

    fn occurs(&self, v: usize, i: usize) -> bool {
        let j = self.root(i);
        if v == j {
            return true;
        }
        match self.entries[j].node {
            Node::Arrow(a, b) => self.occurs(v, a.0) || self.occurs(v, b.0),
            Node::Apply(a, b) | Node::Function(a, b, _) => {
                self.occurs(v, a.0) || self.occurs(v, b.0)
            }
            _ => false,
        }
    }

    fn bind(&mut self, v: usize, i: usize, kinds: bool) -> Result<(), Error> {
        if self.occurs(v, i) {
            return Err(if kinds {
                Error::InfiniteKind
            } else {
                Error::InfiniteType
            });
        }
        self.trail.push(v);
        self.entries[v].link = i;
        Ok(())
    }

    fn solve(&mut self, left: usize, right: usize, kinds: bool) -> Result<(), Error> {
        let a = self.root(left);
        let b = self.root(right);
        if a == b {
            return Ok(());
        }
        if !kinds {
            self.solve(self.entries[a].kind.0, self.entries[b].kind.0, true)?;
        }
        match (self.entries[a].node, self.entries[b].node) {
            (_, Node::Unknown) => self.bind(b, a, kinds),
            (Node::Unknown, _) => self.bind(a, b, kinds),
            (Node::Named(x), Node::Named(y)) if x == y => Ok(()),
            (Node::Arrow(f, x), Node::Arrow(g, y)) => {
                self.solve(x.0, y.0, true)?;
                self.solve(f.0, g.0, true)
            }
            (Node::Apply(f, x), Node::Apply(g, y)) => {
                self.solve(x.0, y.0, false)?;
                self.solve(f.0, g.0, false)
            }
            (Node::Function(x, y, r), Node::Function(u, v, s)) => {
                self.solve(x.0, u.0, false)?;
                self.solve(y.0, v.0, false)?;
                self.solve(r.0, s.0, false)
            }
            _ => Err(if kinds {
                Error::KindMismatch
            } else {
                Error::TypeMismatch
            }),
        }
    }

    // Failed instance candidates must leave no partial substitutions.
    fn finish(&mut self, mark: usize, result: Result<(), Error>) -> Result<(), Error> {
        if result.is_err() {
            while self.trail.len() > mark {
                let i = self.trail[self.trail.len() - 1];
                self.entries[i].link = i;
                self.trail.pop();
            }
        }
        result
    }
    pub fn unify(&mut self, a: Ty, b: Ty) -> Result<(), Error> {
        let mark = self.trail.len();
        let result = self.solve(a.0, b.0, false);
        self.finish(mark, result)
    }
    pub fn unify_kind(&mut self, a: Kind, b: Kind) -> Result<(), Error> {
        let mark = self.trail.len();
        let result = self.solve(a.0, b.0, true);
        self.finish(mark, result)
    }
    pub fn apply(&mut self, f: Ty, x: Ty) -> Result<Ty, Error> {
        let result = self.fresh_kind();
        let expected = self.arrow(self.kind(x), result);
        self.unify_kind(self.kind(f), expected)?;
        Ok(Ty(self.push(Node::Apply(f, x), result)))
    }
    pub fn fun(&mut self, a: Ty, b: Ty, row: Row) -> Result<Ty, Error> {
        let mark = self.trail.len();
        self.unify_kind(self.kind(a), TYPE)?;
        let check = self.unify_kind(self.kind(b), TYPE);
        self.finish(mark, check)?;
        Ok(Ty(self.push(Node::Function(a, b, row), TYPE)))
    }
    fn known(&self, k: Kind) -> bool {
        match self.entries[self.root(k.0)].node {
            Node::Star => true,
            Node::Arrow(a, b) => self.known(a) && self.known(b),
            _ => false,
        }
    }
    fn free(&self, t: Ty, out: &mut Vec<Ty>) {
        let v = self.resolve(t);
        match self.entries[v.0].node {
            Node::Unknown => {
                if !out.contains(&v) {
                    out.push(v);
                }
            }
            Node::Apply(a, b) | Node::Function(a, b, _) => {
                self.free(a, out);
                self.free(b, out);
            }
            _ => (),
        }
    }
    pub fn generalize(&self, body: Ty, env: &[Scheme]) -> Result<Scheme, Error> {
        let mut vars = Vec::new();
        self.free(body, &mut vars);
        let mut local = Vec::new();
        for v in vars {
            let mut shared = false;
            for binding in env {
                if !binding.vars.contains(&v) && self.occurs(v.0, binding.body.0) {
                    shared = true;
                }
            }
            if !shared {
                if !self.known(self.kind(v)) {
                    return Err(Error::AmbiguousKind);
                }
                local.push(v);
            }
        }
        Ok(Scheme { body, vars: local })
    }
    fn replace(&mut self, t: Ty, pairs: &[(Ty, Ty)], open: bool) -> Ty {
        let v = self.resolve(t);
        for &(key, value) in pairs {
            if key == v {
                return value;
            }
        }
        let node = match self.entries[v.0].node {
            Node::Apply(a, b) => {
                Node::Apply(self.replace(a, pairs, false), self.replace(b, pairs, false))
            }
            Node::Function(a, b, r) => {
                // Only open a signature's own arrows. Pure callbacks stay pure.
                let row = if open && self.root(r.0) == PURE.0 {
                    self.row()
                } else {
                    r
                };
                Node::Function(
                    self.replace(a, pairs, false),
                    self.replace(b, pairs, open),
                    row,
                )
            }
            _ => return v,
        };
        Ty(self.push(node, self.kind(v)))
    }
    pub fn instantiate(&mut self, s: &Scheme, open: bool) -> Ty {
        let mut pairs = Vec::new();
        for &v in &s.vars {
            pairs.push((v, self.fresh(self.kind(v))));
        }
        self.replace(s.body, &pairs, open)
    }

    pub fn call(&mut self, f: Ty, arg: Ty, caller: Row, at: usize) -> Result<Ty, Error> {
        let result = self.fresh(TYPE);
        let row = self.row();
        let expected = self.fun(arg, result, row)?;
        self.unify(f, expected)?;
        self.calls.push((row, caller, at));
        Ok(self.resolve(result))
    }
    pub fn keep(&mut self, t: Ty, at: usize) {
        self.kept.push((t, at));
    }
    pub fn uses_console(&self, t: Ty) -> bool {
        match self.entries[self.root(t.0)].node {
            Node::Function(a, b, r) => {
                self.root(r.0) == CONSOLE.0 || self.uses_console(a) || self.uses_console(b)
            }
            Node::Apply(a, b) => self.uses_console(a) || self.uses_console(b),
            _ => false,
        }
    }
    // Console is currently the only surface ability. Calls constrain inclusion,
    // not equality. Revisit callers when a higher-order argument becomes known.
    pub fn abilities(&mut self) -> Result<(), Error> {
        let mark = self.trail.len();
        loop {
            let before = self.trail.len();
            for i in 0..self.calls.len() {
                let (source, target, at) = self.calls[i];
                if self.root(source.0) == CONSOLE.0
                    && self.solve(target.0, CONSOLE.0, false).is_err()
                {
                    return self.finish(mark, Err(Error::MissingConsole(at)));
                }
            }
            if self.trail.len() == before {
                break;
            }
        }
        for &(t, at) in &self.kept {
            if self.uses_console(t) {
                return self.finish(mark, Err(Error::ImpureData(at)));
            }
        }
        Ok(())
    }
}

pub struct Scheme {
    body: Ty,
    vars: Vec<Ty>,
}
impl Scheme {
    pub fn mono(body: Ty) -> Scheme {
        Scheme {
            body,
            vars: Vec::new(),
        }
    }
}

// Resolved terms use unique binder identities. Re-infer a closed lambda
// at each use, so its local call constraints and row variables are fresh too.
#[derive(Clone, Copy)]
pub enum Term {
    Global(usize),
    Local(usize),
    Lambda(usize, usize),
    Call(usize, usize),
    Let(usize, usize, usize),
}
#[derive(Clone, Copy)]
enum Binding {
    Mono(Ty),
    Poly(usize),
}
pub struct Terms {
    pub nodes: Vec<Term>,
    pub globals: Vec<Scheme>,
}

impl Terms {
    fn mentions(&self, i: usize, id: usize) -> bool {
        match self.nodes[i] {
            Term::Global(_) => false,
            Term::Local(x) => x == id,
            Term::Lambda(_, body) => self.mentions(body, id),
            Term::Call(a, b) | Term::Let(_, a, b) => self.mentions(a, id) || self.mentions(b, id),
        }
    }

    pub fn infer(&self, s: &mut Infer, i: usize, row: Row) -> Result<Ty, Error> {
        self.visit(s, i, row, &mut Vec::new())
    }
    fn visit(
        &self,
        s: &mut Infer,
        i: usize,
        row: Row,
        env: &mut Vec<(usize, Binding)>,
    ) -> Result<Ty, Error> {
        match self.nodes[i] {
            Term::Global(g) => Ok(s.instantiate(&self.globals[g], true)),
            Term::Local(id) => {
                for j in (0..env.len()).rev() {
                    if env[j].0 == id {
                        return match env[j].1 {
                            Binding::Mono(t) => Ok(s.resolve(t)),
                            Binding::Poly(value) => self.infer(s, value, row),
                        };
                    }
                }
                Err(Error::UnknownLocal(i))
            }
            Term::Lambda(id, body) => {
                let arg = s.fresh(TYPE);
                let latent = s.row();
                env.push((id, Binding::Mono(arg)));
                let result = self.visit(s, body, latent, env)?;
                env.pop();
                s.fun(arg, result, latent)
            }
            Term::Call(f, x) => {
                let head = self.visit(s, f, row, env)?;
                let arg = self.visit(s, x, row, env)?;
                s.call(head, arg, row, i)
            }
            Term::Let(id, value, body) => {
                let ty = self.visit(s, value, row, env)?;
                let mut binding = Binding::Mono(ty);
                if let Term::Lambda(_, _) = self.nodes[value] {
                    let mut closed = true;
                    for &(outer, _) in &*env {
                        if self.mentions(value, outer) {
                            closed = false;
                        }
                    }
                    if closed {
                        binding = Binding::Poly(value);
                    }
                }
                env.push((id, binding));
                let result = self.visit(s, body, row, env);
                env.pop();
                result
            }
        }
    }
}
