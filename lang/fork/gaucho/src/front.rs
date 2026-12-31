// The two entry syntaxes share one typed body. Expression indices refer
// only to earlier nodes. Local indices are independent of source spelling.
//
// Each line is read as the bootstrap driver (lang/rz with lang/compiler/nonull, nounsafe and noenv) reads
// it: the no-environment and no-unsafe rules over the whole file first, then line by line its syntax
// as a whole, then its names and types. The words of every refusal are the bootstrap's, so a program
// it refuses is refused here on the same line for the same reason.

#[allow(dead_code)]
#[path = "syntax.rs"]
mod syntax;

/// What a value holds: a Nat or a Text, inside `options` layers of Option.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Base {
    Nat,
    Text,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Type {
    pub base: Base,
    pub options: u8,
}

impl Type {
    pub const NAT: Type = Type { base: Base::Nat, options: 0 };
    pub const TEXT: Type = Type { base: Base::Text, options: 0 };
}

#[derive(Clone, Copy)]
pub enum Op {
    /// A Nat literal, at most 18446744073709551615; its digits are the source text.
    Number,
    /// The i-th text of `Checked::texts`, escapes already decoded.
    Text(usize),
    /// The value of the i-th definition.
    Local(usize),
    /// The payload bound by the fold whose slot this is.
    Payload(usize),
    Add(usize, usize),
    Sub(usize, usize),
    Mul(usize, usize),
    Some(usize),
    /// An absent value; its payload type is the expression's type with one Option fewer.
    Nothing,
    /// The empty branch when the option is absent, else the present branch with the payload bound to slot.
    Fold { option: usize, empty: usize, slot: usize, present: usize },
}

#[derive(Clone, Copy)]
pub struct Expr {
    pub start: usize,
    pub end: usize,
    pub ty: Type,
    pub op: Op,
}

pub enum Statement {
    Let(usize, usize),
    Print(usize),
}

/// Where a mistake is, as a byte offset and length in the file, and what it is.
pub struct Mistake {
    pub start: u32,
    pub len: u32,
    pub message: String,
}

/// What a file that has no mistake holds.
pub struct Checked {
    pub definitions: usize,
    pub has_main: bool,
    pub body: Vec<Statement>,
    pub expressions: Vec<Expr>,
    /// Every text literal's printable characters.
    pub texts: Vec<String>,
}

const BAD_VALUE: &str = "expected printable Text, Nat, binding or addition";
const CALLS: &str = "use Some(value), Nothing(type) or fold(option, empty, lambda x: present)";
const SYNTAX: &str = "invalid expression";
const STATEMENT: &str = "expected let or print";
const SIGNATURE: &str = "expected main : Unit ->{Console} Unit or main : Unit -> Unit";
const RESERVED: [&str; 10] = ["null", "Null", "NULL", "nil", "None", "Some", "Nothing", "fold", "Nat", "Text"];
/// Python's keywords: the bootstrap reads each expression as Python, where these are not names.
const KEYWORDS: [&str; 32] = [
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else",
    "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not",
    "or", "pass", "raise", "return", "try", "while", "with", "yield",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Name,
    Text,
    Colon,
    Comma,
    Arrow,
    LeftBrace,
    RightBrace,
    Number,
    Equals,
    Plus,
    Minus,
    Star,
    Open,
    Close,
    Newline,
    /// Input no Gaucho token starts with: a symbol of no meaning or an unclosed text literal.
    Bad,
    End,
}

#[derive(Clone, Copy)]
struct Token {
    kind: Kind,
    start: usize,
    end: usize,
}

/// Match the bootstrap driver's for_gaucho classification before checking syntax.
pub fn first_subset(text: &str) -> bool {
    let mut signature = false;
    for line in text.split(|c| c == '\n' || c == '\r') {
        let code = code_of(line, true);
        let line = code.trim();
        if line.is_empty() {
            continue;
        }
        if !signature {
            if !line.starts_with("main :") {
                return false;
            }
            signature = true;
        } else if !line.starts_with("let ") && !line.starts_with("print ") {
            return false;
        }
    }
    signature
}

pub fn check(text: &str) -> Result<Checked, Mistake> {
    safety(text)?;
    let tokens = tokens(text);
    let mut parser = Parser {
        text,
        tokens,
        at: 0,
        nodes: Vec::new(),
        body: Vec::new(),
        defined: Vec::new(),
        payloads: Vec::new(),
        slots: 0,
        expressions: Vec::new(),
        texts: Vec::new(),
        depth: 0,
    };
    parser.program()
}

fn mistake(start: usize, end: usize, message: &str) -> Mistake {
    Mistake {
        start: start as u32,
        len: (end - start) as u32,
        message: String::from(message),
    }
}

// ---- The rules the bootstrap applies to each line's code before reading it live in syntax.rs, shared
// with whole programs; here a refusal becomes a Mistake at its bytes.

fn safety(text: &str) -> Result<(), Mistake> {
    match syntax::safety(text) {
        Some((s, e, message)) => Err(mistake(s, e, message)),
        None => Ok(()),
    }
}

use syntax::code_of;

// ---- Tokens

/// The file's tokens. What cannot be read is a Bad token, refused as invalid syntax where it is.
fn tokens(text: &str) -> Vec<Token> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        let start = at;
        if byte == b'\n' {
            at += 1;
            found.push(Token { kind: Kind::Newline, start, end: at });
        } else if byte == b' ' || byte == b'\t' || byte == b'\r' {
            at += 1;
        } else if byte == b'-' && at + 1 < bytes.len() && bytes[at + 1] == b'-' {
            while at < bytes.len() && bytes[at] != b'\n' {
                at += 1;
            }
        } else if byte == b'"' {
            at += 1;
            while at < bytes.len() && bytes[at] != b'"' && bytes[at] != b'\n' {
                at += if bytes[at] == b'\\' && at + 1 < bytes.len() && bytes[at + 1] != b'\n' { 2 } else { 1 };
            }
            if at >= bytes.len() || bytes[at] != b'"' {
                found.push(Token { kind: Kind::Bad, start, end: at });
                continue;
            }
            at += 1;
            found.push(Token { kind: Kind::Text, start, end: at });
        } else if byte == b'-' && at + 1 < bytes.len() && bytes[at + 1] == b'>' {
            at += 2;
            found.push(Token { kind: Kind::Arrow, start, end: at });
        } else if byte.is_ascii_digit() {
            while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                at += 1;
            }
            found.push(Token { kind: Kind::Number, start, end: at });
        } else if byte.is_ascii_alphabetic() || byte == b'_' {
            while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                at += 1;
            }
            found.push(Token { kind: Kind::Name, start, end: at });
        } else {
            let kind = match byte {
                b':' => Kind::Colon,
                b',' => Kind::Comma,
                b'{' => Kind::LeftBrace,
                b'}' => Kind::RightBrace,
                b'=' => Kind::Equals,
                b'+' => Kind::Plus,
                b'-' => Kind::Minus,
                b'*' => Kind::Star,
                b'(' => Kind::Open,
                b')' => Kind::Close,
                _ => {
                    let mut end = at + 1;
                    while end < bytes.len() && !text.is_char_boundary(end) {
                        end += 1;
                    }
                    found.push(Token { kind: Kind::Bad, start, end });
                    at = end;
                    continue;
                }
            };
            at += 1;
            found.push(Token { kind, start, end: at });
        }
    }
    found.push(Token { kind: Kind::End, start: bytes.len(), end: bytes.len() });
    found
}

/// Printable as the bootstrap's Python `str.isprintable` counts it, for the characters that matter here:
/// no control character, no separator but the space, no format character such as a zero-width space.
/// Unassigned and private-use code points are not told apart.
fn printable(n: u32) -> bool {
    !(n < 0x20
        || (0x7f..=0xa0).contains(&n)
        || n == 0xad
        || n == 0x1680
        || (0x2000..=0x200f).contains(&n)
        || (0x2028..=0x202f).contains(&n)
        || (0x205f..=0x2064).contains(&n)
        || n == 0x3000
        || n == 0xfeff
        || (0xd800..=0xdfff).contains(&n)
        || n > 0x10ffff)
}

fn hex(digits: &str) -> Option<u32> {
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

/// A literal's characters with Python's escapes decoded, and whether all are printable; None when an
/// escape is not valid Python (`\x` without two hex digits, a short `\u`, a named `\N{...}`).
fn decode(literal: &str) -> Option<(String, bool)> {
    let inner = &literal[1..literal.len() - 1];
    let mut out = String::new();
    let mut printable_all = true;
    let mut put = |out: &mut String, n: u32| {
        printable_all &= printable(n);
        out.push(char::from_u32(n).unwrap_or('\u{fffd}'));
    };
    let mut at = 0;
    while at < inner.len() {
        let c = inner[at..].chars().next()?;
        if c != '\\' {
            put(&mut out, c as u32);
            at += c.len_utf8();
            continue;
        }
        let next = inner[at + 1..].chars().next()?;
        at += 1 + next.len_utf8();
        let simple = match next {
            '\\' => Some(0x5c),
            '\'' => Some(0x27),
            '"' => Some(0x22),
            'a' => Some(7),
            'b' => Some(8),
            'f' => Some(12),
            'n' => Some(10),
            'r' => Some(13),
            't' => Some(9),
            'v' => Some(11),
            _ => None,
        };
        if let Some(n) = simple {
            put(&mut out, n);
        } else if ('0'..='7').contains(&next) {
            let mut n = next as u32 - 48;
            let mut more = 0;
            while more < 2 && at < inner.len() && (b'0'..=b'7').contains(&inner.as_bytes()[at]) {
                n = n * 8 + (inner.as_bytes()[at] - b'0') as u32;
                at += 1;
                more += 1;
            }
            put(&mut out, n);
        } else if next == 'x' || next == 'u' || next == 'U' {
            let width = match next { 'x' => 2, 'u' => 4, _ => 8 };
            let digits = inner.get(at..at + width)?;
            let n = hex(digits).filter(|_| digits.len() == width)?;
            if n > 0x10ffff {
                return None;
            }
            put(&mut out, n);
            at += width;
        } else if next == 'N' {
            return None;
        } else {
            // Python keeps an unknown escape as it is written.
            put(&mut out, 0x5c);
            put(&mut out, next as u32);
        }
    }
    Some((out, printable_all))
}

// ---- The program: each line read whole as syntax, then checked

/// A line's syntax before names and types: what the bootstrap's Python parser would build.
#[derive(Clone)]
enum Node {
    Number(Token),
    Text(Token, String, bool),
    Name(Token),
    Negative(Token),
    Binary(Token, usize, usize),
    Call(Token, Vec<usize>, usize),
    /// `lambda` with its parameters, its body, and whether any parameter has a default value.
    Lambda(Token, Vec<Token>, usize, bool),
}

struct Parser<'a> {
    text: &'a str,
    tokens: Vec<Token>,
    at: usize,
    nodes: Vec<Node>,
    defined: Vec<(&'a str, Type)>,
    /// Payloads of the folds being read, innermost last, with their slots.
    payloads: Vec<(&'a str, Type, usize)>,
    slots: usize,
    expressions: Vec<Expr>,
    texts: Vec<String>,
    body: Vec<Statement>,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Token {
        self.tokens[self.at]
    }

    fn word(&self, token: Token) -> &'a str {
        &self.text[token.start..token.end]
    }

    fn skip_newlines(&mut self) {
        while self.peek().kind == Kind::Newline {
            self.at += 1;
        }
    }

    fn line_ends(&self) -> bool {
        matches!(self.peek().kind, Kind::End | Kind::Newline)
    }

    fn program(&mut self) -> Result<Checked, Mistake> {
        self.skip_newlines();
        let signed = self.word(self.peek()) == "main" && self.tokens[self.at + 1].kind == Kind::Colon;
        let mut console = !signed;
        let mut main = signed;
        if signed {
            let first = self.text.split('\n').next().unwrap_or("");
            let first = code_of(first, false);
            let first = first.trim_end();
            if first != "main : Unit ->{Console} Unit" && first != "main : Unit -> Unit" {
                return Err(mistake(0, first.len(), SIGNATURE));
            }
            console = first.contains("{Console}");
            while !self.line_ends() {
                self.at += 1;
            }
            self.skip_newlines();
        }
        while self.peek().kind != Kind::End {
            let first = self.peek();
            let word = self.word(first);
            let next = self.tokens[self.at + 1];
            if signed && word == "print" {
                // `print`, at least one space, then the expression.
                if next.start == first.end || matches!(next.kind, Kind::End | Kind::Newline) {
                    return Err(mistake(first.start, first.end, STATEMENT));
                }
                self.at += 1;
                let id = self.line()?;
                self.print(first, id, console)?;
            } else {
                if signed {
                    if word != "let" || next.start == first.end {
                        return Err(mistake(first.start, first.end, STATEMENT));
                    }
                    self.at += 1;
                }
                let name = self.peek();
                let word = self.word(name);
                let lower = word.as_bytes().first().map_or(false, |b| b.is_ascii_lowercase());
                let equals = self.tokens[self.at + 1];
                if signed && (name.kind != Kind::Name || equals.kind != Kind::Equals || !lower) {
                    return Err(mistake(name.start, name.end, STATEMENT));
                }
                if name.kind != Kind::Name {
                    return Err(mistake(name.start, name.end, "expected a binding name"));
                }
                if equals.kind != Kind::Equals {
                    return Err(mistake(equals.start, equals.end, &format!("expected `=` after `{word}`")));
                }
                self.at += 2;
                if matches!(self.peek().kind, Kind::End | Kind::Newline) {
                    return Err(mistake(name.start, equals.end, if signed { STATEMENT } else { SYNTAX }));
                }
                if !signed && word == "main" && !main {
                    let first = self.peek();
                    if self.word(first) != "print" {
                        return Err(mistake(first.start, first.end, "expected `print`"));
                    }
                    self.at += 1;
                    let id = self.line()?;
                    self.print(first, id, console)?;
                    main = true;
                } else {
                    let id = self.line()?;
                    if RESERVED.contains(&word) || matches!(word, "print" | "let" | "lambda" | "unsafe") {
                        return Err(mistake(name.start, name.end, &format!("{word} is reserved, choose a binding name")));
                    }
                    if (word == "main" && main) || self.defined.iter().any(|it| it.0 == word) {
                        return Err(mistake(name.start, name.end, &format!("duplicate binding {word}")));
                    }
                    self.body.push(Statement::Let(self.defined.len(), id));
                    self.defined.push((word, self.expressions[id].ty));
                }
            }
            self.skip_newlines();
        }
        if !main {
            return Err(mistake(0, 0, "a Gaucho program needs a definition of `main`"));
        }
        Ok(Checked {
            definitions: self.defined.len() + 1,
            has_main: main,
            body: std::mem::take(&mut self.body),
            expressions: std::mem::take(&mut self.expressions),
            texts: std::mem::take(&mut self.texts),
        })
    }

    /// The rest of the line as one expression: its syntax, then its names and types.
    fn line(&mut self) -> Result<usize, Mistake> {
        self.nodes.clear();
        let root = self.syntax(0)?;
        if !self.line_ends() {
            let t = self.peek();
            return Err(mistake(t.start, t.end, SYNTAX));
        }
        self.typed(root)
    }

    fn print(&mut self, first: Token, id: usize, console: bool) -> Result<(), Mistake> {
        let e = self.expressions[id];
        if e.ty.options > 0 {
            return Err(mistake(first.start, e.end, "handle both Option cases with fold before printing"));
        }
        if !console {
            return Err(mistake(first.start, first.end, "print requires Console in the main signature"));
        }
        self.body.push(Statement::Print(id));
        Ok(())
    }

    fn node(&mut self, node: Node) -> usize {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    // -- Syntax, as Python reads the bootstrap's expressions: lambda lowest, then + and -, then *,
    // then unary minus, then calls and parentheses.

    fn syntax(&mut self, min: usize) -> Result<usize, Mistake> {
        let t = self.peek();
        if self.depth >= 128 {
            return Err(mistake(t.start, t.end, "expression nested too deeply"));
        }
        self.depth += 1;
        let result = self.syntax_inner(min);
        self.depth -= 1;
        result
    }

    fn syntax_inner(&mut self, min: usize) -> Result<usize, Mistake> {
        let t = self.peek();
        if min == 0 && t.kind == Kind::Name && self.word(t) == "lambda" {
            self.at += 1;
            let mut params = Vec::new();
            let mut defaults = false;
            while self.peek().kind != Kind::Colon {
                let p = self.peek();
                let w = self.word(p);
                if p.kind != Kind::Name || KEYWORDS.contains(&w) || matches!(w, "None" | "True" | "False") {
                    return Err(mistake(p.start, p.end, SYNTAX));
                }
                params.push(p);
                self.at += 1;
                if self.peek().kind == Kind::Equals {
                    self.at += 1;
                    self.syntax(1)?;
                    defaults = true;
                }
                match self.peek().kind {
                    Kind::Comma => self.at += 1,
                    Kind::Colon => {}
                    _ => {
                        let q = self.peek();
                        return Err(mistake(q.start, q.end, SYNTAX));
                    }
                }
            }
            self.at += 1;
            let body = self.syntax(0)?;
            return Ok(self.node(Node::Lambda(t, params, body, defaults)));
        }
        let mut left = self.unary()?;
        loop {
            let operator = self.peek();
            let prec = match operator.kind {
                Kind::Plus | Kind::Minus => 1,
                Kind::Star => 2,
                _ => break,
            };
            if prec < min.max(1) {
                break;
            }
            self.at += 1;
            let right = self.syntax(prec + 1)?;
            left = self.node(Node::Binary(operator, left, right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<usize, Mistake> {
        let t = self.peek();
        self.at += 1;
        match t.kind {
            Kind::Minus => {
                let inner = self.syntax(3)?;
                let _ = inner;
                Ok(self.node(Node::Negative(t)))
            }
            Kind::Open => {
                let inside = self.syntax(0)?;
                let close = self.peek();
                if close.kind != Kind::Close {
                    return Err(mistake(close.start, close.end, SYNTAX));
                }
                self.at += 1;
                Ok(inside)
            }
            Kind::Number => {
                let digits = self.word(t);
                if !digits.bytes().all(|b| b.is_ascii_digit()) || (digits.len() > 1 && digits.starts_with('0')) {
                    return Err(mistake(t.start, t.end, SYNTAX));
                }
                Ok(self.node(Node::Number(t)))
            }
            Kind::Text => {
                let Some((text, printable)) = decode(self.word(t)) else {
                    return Err(mistake(t.start, t.end, SYNTAX));
                };
                Ok(self.node(Node::Text(t, text, printable)))
            }
            Kind::Name if !KEYWORDS.contains(&self.word(t)) => {
                if self.peek().kind != Kind::Open {
                    return Ok(self.node(Node::Name(t)));
                }
                self.at += 1;
                let mut args = Vec::new();
                while self.peek().kind != Kind::Close {
                    args.push(self.syntax(0)?);
                    match self.peek().kind {
                        Kind::Comma => self.at += 1,
                        Kind::Close => {}
                        _ => {
                            let q = self.peek();
                            return Err(mistake(q.start, q.end, SYNTAX));
                        }
                    }
                }
                let end = self.peek().end;
                self.at += 1;
                Ok(self.node(Node::Call(t, args, end)))
            }
            _ => Err(mistake(t.start, t.end, SYNTAX)),
        }
    }

    // -- Names and types, in the bootstrap's order.

    fn push(&mut self, start: usize, end: usize, ty: Type, op: Op) -> usize {
        self.expressions.push(Expr { start, end, ty, op });
        self.expressions.len() - 1
    }

    fn typed(&mut self, id: usize) -> Result<usize, Mistake> {
        match self.nodes[id].clone() {
            Node::Number(t) => {
                if self.word(t).len() > 20 || self.word(t).parse::<u64>().is_err() {
                    return Err(mistake(t.start, t.end, BAD_VALUE));
                }
                Ok(self.push(t.start, t.end, Type::NAT, Op::Number))
            }
            Node::Text(t, text, printable) => {
                if !printable {
                    return Err(mistake(t.start, t.end, BAD_VALUE));
                }
                self.texts.push(text);
                Ok(self.push(t.start, t.end, Type::TEXT, Op::Text(self.texts.len() - 1)))
            }
            Node::Name(t) => {
                let name = self.word(t);
                if name == "None" {
                    return Err(mistake(t.start, t.end, "use Nothing(Nat) or Nothing(Text) for explicit absence"));
                }
                if name == "True" || name == "False" {
                    return Err(mistake(t.start, t.end, BAD_VALUE));
                }
                if RESERVED.contains(&name) {
                    return Err(mistake(t.start, t.end, &format!("{name} is reserved, choose a binding name")));
                }
                if let Some(&(_, ty, slot)) = self.payloads.iter().rev().find(|it| it.0 == name) {
                    return Ok(self.push(t.start, t.end, ty, Op::Payload(slot)));
                }
                let Some(i) = self.defined.iter().position(|it| it.0 == name) else {
                    return Err(mistake(t.start, t.end, &format!("unknown binding {name}")));
                };
                Ok(self.push(t.start, t.end, self.defined[i].1, Op::Local(i)))
            }
            Node::Negative(t) | Node::Lambda(t, _, _, _) => Err(mistake(t.start, t.end, BAD_VALUE)),
            Node::Binary(operator, a, b) => {
                let left = self.typed(a)?;
                let right = self.typed(b)?;
                let (x, y) = (self.expressions[left], self.expressions[right]);
                if x.ty != Type::NAT || y.ty != Type::NAT {
                    let message = if operator.kind == Kind::Plus {
                        "addition requires two Nat values"
                    } else {
                        "arithmetic requires two Nat values"
                    };
                    return Err(mistake(operator.start, operator.end, message));
                }
                let op = match operator.kind {
                    Kind::Plus => Op::Add(left, right),
                    Kind::Minus => Op::Sub(left, right),
                    _ => Op::Mul(left, right),
                };
                Ok(self.push(x.start, y.end, Type::NAT, op))
            }
            Node::Call(t, args, end) => self.call(t, args, end),
        }
    }

    /// `Some(value)`, `Nothing(Nat)`, `Nothing(Text)` or `fold(option, empty, lambda x: present)`.
    fn call(&mut self, t: Token, args: Vec<usize>, end: usize) -> Result<usize, Mistake> {
        let name = self.word(t);
        if name == "Some" && args.len() == 1 {
            let inner = self.typed(args[0])?;
            let mut ty = self.expressions[inner].ty;
            if ty.options >= 64 {
                return Err(mistake(t.start, end, "expression nested too deeply"));
            }
            ty.options += 1;
            return Ok(self.push(t.start, end, ty, Op::Some(inner)));
        }
        if name == "Nothing" && args.len() == 1 {
            let ty = match &self.nodes[args[0]] {
                Node::Name(p) if self.word(*p) == "Nat" => Type::NAT,
                Node::Name(p) if self.word(*p) == "Text" => Type::TEXT,
                _ => return Err(mistake(t.start, end, "Nothing needs an explicit Nat or Text payload type")),
            };
            return Ok(self.push(t.start, end, Type { options: 1, ..ty }, Op::Nothing));
        }
        let lambda = args.get(2).and_then(|&l| match &self.nodes[l] {
            Node::Lambda(_, params, body, defaults) => Some((params.clone(), *body, *defaults)),
            _ => None,
        });
        let (params, body, defaults) = match lambda {
            Some(it) if name == "fold" && args.len() == 3 => it,
            _ => return Err(mistake(t.start, end, CALLS)),
        };
        let option = self.typed(args[0])?;
        let o = self.expressions[option];
        if o.ty.options == 0 {
            return Err(mistake(o.start, o.end, "fold requires an Option"));
        }
        let payload = Type { options: o.ty.options - 1, ..o.ty };
        let empty = self.typed(args[1])?;
        if params.len() != 1 || defaults {
            return Err(mistake(t.start, end, "present branch needs exactly one payload binding"));
        }
        let binder = params[0];
        let word = self.word(binder);
        if RESERVED.contains(&word) {
            return Err(mistake(binder.start, binder.end, &format!("{word} is reserved, choose a binding name")));
        }
        if self.defined.iter().any(|it| it.0 == word) || self.payloads.iter().any(|it| it.0 == word) {
            return Err(mistake(binder.start, binder.end, &format!("payload binding would shadow {word}")));
        }
        let slot = self.slots;
        self.slots += 1;
        self.payloads.push((word, payload, slot));
        let present = self.typed(body);
        self.payloads.pop();
        let present = present?;
        let (a, b) = (self.expressions[empty], self.expressions[present]);
        if a.ty != b.ty {
            return Err(mistake(t.start, end, "both fold branches must return the same type"));
        }
        Ok(self.push(t.start, end, a.ty, Op::Fold { option, empty, slot, present }))
    }
}
