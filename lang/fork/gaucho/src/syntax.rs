// Gaucho's surface syntax: tokens with layout, then declarations, types, expressions and patterns,
// the same language the bootstrap type-class compiler (lang/compiler/hkt/rzc.py) reads, with the same
// refusals at the same line and column. Nodes live in arenas and refer to each other by index.
// Ordinary Rust: rustc checks this file as it is, and the Rattle fork builds it with its Rust dialect.

/// A place in the file: line and column from 1, both counted in characters; line 0 is the end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct At {
    pub line: u32,
    pub col: u32,
    /// Which file of a compilation, 0 when there is one.
    pub file: u16,
}

pub struct Refusal {
    pub at: At,
    pub message: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TokKind {
    Name,
    Keyword,
    Number,
    Text,
    Symbol,
    Newline,
    Indent,
    Dedent,
    End,
}

#[derive(Clone, Debug)]
pub struct Tok {
    pub kind: TokKind,
    pub text: String,
    pub at: At,
}

const KEYWORDS: [&str; 11] = ["data", "class", "instance", "extends", "match", "with", "if", "then", "else", "let", "in"];

#[derive(Clone, Debug)]
pub enum Lit {
    Nat(u64),
    Text(String),
}

#[derive(Clone, Debug)]
pub enum Pat {
    Var(String),
    Wild,
    Lit(Lit),
    Con(String, Vec<usize>),
    As(String, usize),
    Or(Vec<usize>),
}

#[derive(Clone, Debug)]
pub enum TySyn {
    Con(String),
    Var(String),
    App(usize, usize),
    Fun(usize, usize, Option<String>),
}

#[derive(Clone, Debug)]
pub enum KindSyn {
    Type,
    Arrow(usize, usize),
}

#[derive(Clone, Debug)]
pub struct Constraint {
    pub class: String,
    pub args: Vec<usize>,
    pub at: At,
}

#[derive(Clone, Debug)]
pub struct Scheme {
    pub given: Vec<Constraint>,
    pub ty: usize,
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub pat: usize,
    pub guard: Option<usize>,
    pub body: usize,
}

#[derive(Clone, Debug)]
pub enum Expr {
    Nat(u64),
    Text(String),
    Bool(bool),
    Unit,
    Var(String),
    Con(String),
    App(usize, Vec<usize>),
    Op(String, usize, usize),
    Lam(String, usize),
    PLam(Vec<usize>, usize),
    Let(String, usize, usize),
    PLet(usize, usize, usize),
    If(usize, usize, usize),
    Match(usize, Vec<Arm>),
    Seq(usize, usize),
}

#[derive(Clone, Debug)]
pub struct Def {
    pub name: String,
    pub pats: Vec<usize>,
    pub body: usize,
    pub at: At,
}

#[derive(Clone, Debug)]
pub struct Ctor {
    pub name: String,
    pub fields: Vec<usize>,
    pub at: At,
}

#[derive(Clone, Debug)]
pub struct Method {
    pub name: String,
    pub scheme: Scheme,
    pub at: At,
}

#[derive(Clone, Debug)]
pub enum Decl {
    Sig(String, Scheme, At),
    Data(String, Vec<String>, Vec<Ctor>, At),
    Class(String, Vec<(String, usize)>, Vec<String>, Vec<Method>, At),
    Instance(String, Vec<usize>, Vec<Def>, At),
    Def(Def),
}

/// A parsed file: its declarations and the arenas they index.
#[derive(Default)]
pub struct Program {
    pub decls: Vec<Decl>,
    pub exprs: Vec<(Expr, At)>,
    pub pats: Vec<(Pat, At)>,
    pub types: Vec<(TySyn, At)>,
    pub kinds: Vec<KindSyn>,
}

// ---- The rules the bootstrap applies to each line's code before reading it: no ambient environment
// (all lines first), then no unsafe. Text literals and `--` comments are not code.

const ENVIRONMENT: [&str; 22] = [
    "env", "environ", "environment", "environb", "getenv", "get_env", "setenv", "set_env", "unsetenv",
    "unset_env", "putenv", "put_env", "clearenv", "getenvironmentvariable", "getenvironmentvariables",
    "getenvironment", "setenvironmentvariable", "option_env", "set_var", "remove_var", "dotenv", "processenv",
];

/// The first piece of code in a source that reaches outside the language, as the bootstrap finds it: an
/// environment word on any line first, then unsafe, raw pointers, uninitialised storage, foreign code
/// and assembly. Text literals and `--` comments are not code. Byte range and the bootstrap's words.
pub fn safety(text: &str) -> Option<(usize, usize, &'static str)> {
    // Lines end where the lexer ends them, at \n, \r\n or a lone \r, so a comment never hides a next line.
    let mut lines = Vec::new();
    let (mut start, bytes) = (0, text.as_bytes());
    let mut at = 0;
    while at <= bytes.len() {
        if at == bytes.len() || bytes[at] == b'\n' || bytes[at] == b'\r' {
            lines.push((start, &text[start..at]));
            at += if at + 1 < bytes.len() && bytes[at] == b'\r' && bytes[at + 1] == b'\n' { 2 } else { 1 };
            start = at;
        } else {
            at += 1;
        }
    }
    for &(at, line) in &lines {
        let code = code_of(line, false);
        if let Some(&(s, e)) = words(&code).iter().find(|&&(s, e)| ENVIRONMENT.contains(&code[s..e].to_ascii_lowercase().as_str())) {
            return Some((at + s, at + e,
                "no ambient environment in Rattle Zen; pass typed settings or a scoped service explicitly"));
        }
    }
    for &(at, line) in &lines {
        let code = code_of(line, true);
        if let Some((message, (s, e))) = unsafe_rule(&code) {
            return Some((at + s, at + e, message));
        }
    }
    None
}

/// The line with each text literal blanked to the same length and everything after `--` dropped, so
/// offsets in it are offsets in the line. Single-quoted literals count only for the no-unsafe rules.
pub fn code_of(line: &str, single: bool) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    while at < bytes.len() {
        let quote = bytes[at];
        if quote == b'"' || (single && quote == b'\'') {
            let mut end = at + 1;
            while end < bytes.len() && bytes[end] != quote {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            if end < bytes.len() {
                out.push(quote as char);
                out.extend(std::iter::repeat(' ').take(end - at - 1));
                out.push(quote as char);
                at = end + 1;
                continue;
            }
        }
        let ch = line[at..].chars().next().unwrap_or(' ');
        out.push(ch);
        at += ch.len_utf8();
    }
    match out.find("--") {
        Some(cut) => out[..cut].to_string(),
        None => out,
    }
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Each word (ASCII letters, digits and `_`) of a line as a byte range.
fn words(code: &str) -> Vec<(usize, usize)> {
    let bytes = code.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if is_word(bytes[at]) {
            let start = at;
            while at < bytes.len() && is_word(bytes[at]) {
                at += 1;
            }
            found.push((start, at));
        } else {
            at += 1;
        }
    }
    found
}

/// A symbol, then optional spaces, then a word from the list: `* const`, `& raw`.
fn after_symbol(code: &str, symbol: char, list: &[&str]) -> Option<(usize, usize)> {
    words(code).into_iter().find(|&(s, e)| {
        list.contains(&&code[s..e]) && code[..s].trim_end().ends_with(symbol)
    })
}

fn unsafe_rule(code: &str) -> Option<(&'static str, (usize, usize))> {
    let word = |list: &[&str], prefixes: &[&str]| {
        words(code).into_iter().find(|&(s, e)| list.contains(&&code[s..e]) || prefixes.iter().any(|p| code[s..e].starts_with(p)))
    };
    if let Some(at) = word(&["unsafe"], &[]) {
        return Some(("unsafe is not part of Rattle Zen: no code can opt out of the language rules", at));
    }
    let raw = after_symbol(code, '*', &["const", "mut"])
        .or_else(|| after_symbol(code, '&', &["raw"]))
        .or_else(|| word(&["null_mut", "ptr", "pointer", "as_ptr", "addr_of"], &[]));
    if let Some(at) = raw {
        return Some(("raw pointers are not part of Rattle Zen: pass the value itself, or an Option or Result for absence", at));
    }
    if let Some(at) = word(&["zeroed", "MaybeUninit"], &["uninit", "assume_init", "transmute"]) {
        return Some(("zero-filled or uninitialised storage is not part of Rattle Zen: give every value when it is made", at));
    }
    let attribute = code.find('#').filter(|&h| {
        let rest = code[h + 1..].trim_start();
        let rest = if rest.starts_with('!') { rest[1..].trim_start() } else { rest };
        rest.starts_with('[')
    });
    if let Some(at) = word(&["extern", "no_mangle", "ffi", "link_name"], &[]).or(attribute.map(|h| (h, h + 1))) {
        return Some(("foreign code and compiler attributes are not part of Rattle Zen: there is no C interface", at));
    }
    if let Some(at) = word(&["asm", "global_asm"], &[]) {
        return Some(("inline assembly is not part of Rattle Zen", at));
    }
    None
}

/// The place of a byte of a file as the lexer counts it: lines broken at \n, \r\n or \r, columns in characters.
pub fn at_byte(text: &str, byte: usize, file: u16) -> At {
    let (mut line, mut col, mut last) = (1u32, 1u32, '\0');
    for (i, c) in text.char_indices() {
        if i >= byte {
            break;
        }
        if c == '\n' && last == '\r' {
        } else if c == '\n' || c == '\r' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
        last = c;
    }
    At { line, col, file }
}

fn refuse<T>(at: At, message: String) -> Result<T, Refusal> {
    Err(Refusal { at, message })
}

fn is_digit(c: char) -> bool {
    c.is_ascii_digit()
}
fn starts_name(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}
fn in_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '\''
}

// The character as Python's repr shows it, so refusals read the same.
fn shown(c: char) -> String {
    if c == '\'' {
        String::from("\"'\"")
    } else if c == '\\' {
        String::from("'\\\\'")
    } else {
        format!("'{c}'")
    }
}

fn lines(text: &str) -> Vec<Vec<char>> {
    let mut out = Vec::new();
    let mut line = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' || c == '\r' {
            out.push(line);
            line = Vec::new();
            if c == '\r' && i + 1 < chars.len() && chars[i + 1] == '\n' {
                i += 1;
            }
        } else {
            line.push(c);
        }
        i += 1;
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

// A line that is only a comment, `--` not followed by `>`.
fn comment_line(line: &[char]) -> bool {
    let mut i = 0;
    while i < line.len() && line[i].is_whitespace() {
        i += 1;
    }
    i + 1 < line.len() && line[i] == '-' && line[i + 1] == '-' && !(i + 2 < line.len() && line[i + 2] == '>')
}

/// Tokens with layout: NEWLINE, INDENT and DEDENT outside brackets, as the bootstrap compiler makes them.
pub fn lex(text: &str) -> Result<Vec<Tok>, Refusal> {
    lex_file(text, 0)
}

/// The tokens of one file of several, its places marked with its number.
pub fn lex_file(text: &str, file: u16) -> Result<Vec<Tok>, Refusal> {
    let mut out = Vec::new();
    let mut stack: Vec<usize> = vec![0];
    let mut depth = 0usize;
    let end = At { line: 0, col: 0, file };
    for (index, full) in lines(text).iter().enumerate() {
        let number = index as u32 + 1;
        let body: &[char] = if comment_line(full) {
            let mut cut = 0;
            while !(full[cut] == '-' && full[cut + 1] == '-') {
                cut += 1;
            }
            &full[..cut]
        } else {
            &full[..]
        };
        if body.iter().all(|c| c.is_whitespace()) {
            continue;
        }
        let mut col = 0;
        while col < body.len() && body[col] == ' ' {
            col += 1;
        }
        if depth == 0 {
            let at = At { line: number, col: col as u32 + 1, file };
            if col > stack[stack.len() - 1] {
                stack.push(col);
                out.push(Tok { kind: TokKind::Indent, text: String::new(), at });
            }
            while col < stack[stack.len() - 1] {
                stack.pop();
                out.push(Tok { kind: TokKind::Dedent, text: String::new(), at });
            }
            if col != stack[stack.len() - 1] {
                return refuse(at, String::from("indentation does not match any outer line"));
            }
        }
        let mut pos = 0;
        while pos < body.len() {
            let c = body[pos];
            let at = At { line: number, col: pos as u32 + 1, file };
            let start = pos;
            let next = |k: usize| if pos + k < body.len() { body[pos + k] } else { '\0' };
            if c == ' ' || c == '\t' {
                while pos < body.len() && (body[pos] == ' ' || body[pos] == '\t') {
                    pos += 1;
                }
                continue;
            }
            if c == '-' && next(1) == '-' && next(2) != '>' {
                break;
            }
            let kind;
            if is_digit(c) {
                while pos < body.len() && is_digit(body[pos]) {
                    pos += 1;
                }
                kind = TokKind::Number;
            } else if c == '"' {
                let mut j = pos + 1;
                let mut closed = false;
                while j < body.len() {
                    if body[j] == '"' {
                        closed = true;
                        break;
                    }
                    if body[j] == '\\' {
                        if j + 1 >= body.len() {
                            break;
                        }
                        j += 1;
                    }
                    j += 1;
                }
                if !closed {
                    return refuse(at, format!("unexpected character {}", shown(c)));
                }
                pos = j + 1;
                kind = TokKind::Text;
            } else if starts_name(c) {
                while pos < body.len() && in_name(body[pos]) {
                    pos += 1;
                }
                kind = TokKind::Name;
            } else {
                let two: String = [c, next(1)].iter().collect();
                if two == "->" || two == "=>" || two == "++" || two == "==" {
                    pos += 2;
                } else if "-+*<:=|\\(),{}@".contains(c) {
                    pos += 1;
                } else {
                    return refuse(at, format!("unexpected character {}", shown(c)));
                }
                kind = TokKind::Symbol;
            }
            let value: String = body[start..pos].iter().collect();
            if kind == TokKind::Name && value == "null" {
                return refuse(at, "null is reserved, choose a binding name".to_string());
            }
            let kind = if kind == TokKind::Name && KEYWORDS.contains(&value.as_str()) { TokKind::Keyword } else { kind };
            if value == "(" || value == "{" {
                depth += 1;
            } else if (value == ")" || value == "}") && depth > 0 {
                depth -= 1;
            }
            out.push(Tok { kind, text: value, at });
        }
        if depth == 0 {
            out.push(Tok { kind: TokKind::Newline, text: String::new(), at: At { line: number, col: body.len() as u32 + 1, file } });
        }
    }
    while stack.len() > 1 {
        stack.pop();
        out.push(Tok { kind: TokKind::Dedent, text: String::new(), at: end });
    }
    out.push(Tok { kind: TokKind::End, text: String::new(), at: end });
    Ok(out)
}

fn kind_name(k: TokKind) -> &'static str {
    match k {
        TokKind::Name => "name",
        TokKind::Keyword => "kw",
        TokKind::Number => "num",
        TokKind::Text => "str",
        TokKind::Symbol => "sym",
        TokKind::Newline => "NEWLINE",
        TokKind::Indent => "INDENT",
        TokKind::Dedent => "DEDENT",
        TokKind::End => "EOF",
    }
}

fn unescape(quoted: &str) -> String {
    let inner: Vec<char> = quoted.chars().collect();
    let inner = &inner[1..inner.len() - 1];
    let mut out = String::new();
    let mut i = 0;
    while i < inner.len() {
        if inner[i] == '\\' && i + 1 < inner.len() {
            let c = inner[i + 1];
            out.push(if c == 'n' { '\n' } else if c == 't' { '\t' } else { c });
            i += 2;
        } else {
            out.push(inner[i]);
            i += 1;
        }
    }
    out
}

const NAT_LIMIT: &str = "18446744073709551616";
fn nat(text: &str) -> Option<u64> {
    let digits = text.trim_start_matches('0');
    if digits.len() > NAT_LIMIT.len() || (digits.len() == NAT_LIMIT.len() && digits >= NAT_LIMIT) {
        return None;
    }
    Some(if digits.is_empty() { 0 } else { digits.parse::<u64>().ok()? })
}

pub struct Parser {
    t: Vec<Tok>,
    i: usize,
    pub out: Program,
}

type R<T> = Result<T, Refusal>;

impl Parser {
    pub fn new(tokens: Vec<Tok>) -> Parser {
        Parser { t: tokens, i: 0, out: Program::default() }
    }
    /// Read another file into the same declarations and arenas.
    pub fn restart(&mut self, tokens: Vec<Tok>) {
        self.t = tokens;
        self.i = 0;
    }
    fn peek(&self, k: usize) -> &Tok {
        &self.t[(self.i + k).min(self.t.len() - 1)]
    }
    fn at(&self, text: &str) -> bool {
        let tok = self.peek(0);
        tok.text == text && tok.kind != TokKind::Text
    }
    fn at_kw(&self, text: &str) -> bool {
        let tok = self.peek(0);
        tok.text == text && tok.kind == TokKind::Keyword
    }
    fn take(&mut self, text: &str) -> R<Tok> {
        let tok = self.peek(0).clone();
        if tok.text != text || tok.kind == TokKind::Text {
            let found = if tok.text.is_empty() { kind_name(tok.kind).to_string() } else { tok.text.clone() };
            return refuse(tok.at, format!("expected {text}, found {found}"));
        }
        self.i += 1;
        Ok(tok)
    }
    fn take_kind(&mut self, kind: TokKind) -> R<Tok> {
        let tok = self.peek(0).clone();
        if tok.kind != kind {
            let found = if tok.text.is_empty() { kind_name(tok.kind).to_string() } else { tok.text.clone() };
            return refuse(tok.at, format!("expected {}, found {found}", kind_name(kind)));
        }
        self.i += 1;
        Ok(tok)
    }
    fn skip_newlines(&mut self) {
        while self.peek(0).kind == TokKind::Newline {
            self.i += 1;
        }
    }
    fn lower(&mut self) -> R<Tok> {
        let tok = self.take_kind(TokKind::Name)?;
        let c = tok.text.chars().next().unwrap_or(' ');
        if !c.is_lowercase() && c != '_' {
            return refuse(tok.at, format!("expected a lower-case name, found {}", tok.text));
        }
        Ok(tok)
    }
    fn upper(&mut self) -> R<Tok> {
        let tok = self.take_kind(TokKind::Name)?;
        if !tok.text.chars().next().unwrap_or(' ').is_uppercase() {
            return refuse(tok.at, format!("expected a capitalised name, found {}", tok.text));
        }
        Ok(tok)
    }
    fn starts_type(&self) -> bool {
        self.peek(0).kind == TokKind::Name || self.at("(")
    }
    fn starts_pattern(&self) -> bool {
        matches!(self.peek(0).kind, TokKind::Name | TokKind::Number | TokKind::Text) || self.at("(")
    }
    fn ex(&mut self, e: Expr, at: At) -> usize {
        self.out.exprs.push((e, at));
        self.out.exprs.len() - 1
    }
    fn pat(&mut self, p: Pat, at: At) -> usize {
        self.out.pats.push((p, at));
        self.out.pats.len() - 1
    }
    fn ty(&mut self, t: TySyn, at: At) -> usize {
        self.out.types.push((t, at));
        self.out.types.len() - 1
    }

    pub fn program(&mut self) -> R<()> {
        self.skip_newlines();
        while self.peek(0).kind != TokKind::End {
            let d = self.decl()?;
            self.out.decls.push(d);
            self.skip_newlines();
        }
        Ok(())
    }

    fn decl(&mut self) -> R<Decl> {
        if self.at_kw("data") {
            return self.data();
        }
        if self.at_kw("class") {
            return self.klass();
        }
        if self.at_kw("instance") {
            return self.instance();
        }
        let tok = self.peek(0).clone();
        if tok.kind == TokKind::Name && self.peek(1).text == ":" {
            let name = self.lower()?;
            self.take(":")?;
            let scheme = self.scheme()?;
            self.take_kind(TokKind::Newline)?;
            return Ok(Decl::Sig(name.text, scheme, tok.at));
        }
        Ok(Decl::Def(self.define()?))
    }

    fn data(&mut self) -> R<Decl> {
        let at = self.take("data")?.at;
        let name = self.upper()?.text;
        let mut params = Vec::new();
        while self.peek(0).kind == TokKind::Name {
            params.push(self.lower()?.text);
        }
        self.take("=")?;
        let mut ctors = vec![self.ctor()?];
        while self.at("|") {
            self.take("|")?;
            ctors.push(self.ctor()?);
        }
        self.take_kind(TokKind::Newline)?;
        Ok(Decl::Data(name, params, ctors, at))
    }

    fn ctor(&mut self) -> R<Ctor> {
        let tok = self.upper()?;
        let mut fields = Vec::new();
        while self.starts_type() {
            fields.push(self.atype()?);
        }
        Ok(Ctor { name: tok.text, fields, at: tok.at })
    }

    fn kind(&mut self) -> R<usize> {
        let k = if self.at("(") {
            self.take("(")?;
            let k = self.kind()?;
            self.take(")")?;
            k
        } else {
            let tok = self.take_kind(TokKind::Name)?;
            if tok.text != "Type" {
                return refuse(tok.at, format!("a kind is Type or k -> k, not {}", tok.text));
            }
            self.out.kinds.push(KindSyn::Type);
            self.out.kinds.len() - 1
        };
        if self.at("->") {
            self.take("->")?;
            let r = self.kind()?;
            self.out.kinds.push(KindSyn::Arrow(k, r));
            return Ok(self.out.kinds.len() - 1);
        }
        Ok(k)
    }

    fn klass(&mut self) -> R<Decl> {
        let at = self.take("class")?.at;
        let name = self.upper()?.text;
        let mut params = Vec::new();
        while self.at("(") {
            self.take("(")?;
            let var = self.lower()?.text;
            self.take(":")?;
            let k = self.kind()?;
            params.push((var, k));
            self.take(")")?;
        }
        if params.is_empty() {
            return refuse(at, format!("class {name} needs a parameter such as (f : Type -> Type)"));
        }
        let mut supers = Vec::new();
        if self.at("extends") {
            self.take("extends")?;
            supers.push(self.upper()?.text);
            while self.at(",") {
                self.take(",")?;
                supers.push(self.upper()?.text);
            }
        }
        self.take_kind(TokKind::Newline)?;
        self.take_kind(TokKind::Indent)?;
        let mut methods = Vec::new();
        while self.peek(0).kind != TokKind::Dedent {
            let tok = self.lower()?;
            self.take(":")?;
            let scheme = self.scheme()?;
            methods.push(Method { name: tok.text, scheme, at: tok.at });
            self.take_kind(TokKind::Newline)?;
        }
        self.take_kind(TokKind::Dedent)?;
        Ok(Decl::Class(name, params, supers, methods, at))
    }

    fn instance(&mut self) -> R<Decl> {
        let at = self.take("instance")?.at;
        let name = self.upper()?.text;
        let mut args = vec![self.atype()?];
        while self.starts_type() {
            args.push(self.atype()?);
        }
        self.take_kind(TokKind::Newline)?;
        let mut members = Vec::new();
        if self.peek(0).kind == TokKind::Indent {
            self.take_kind(TokKind::Indent)?;
            while self.peek(0).kind != TokKind::Dedent {
                members.push(self.define()?);
            }
            self.take_kind(TokKind::Dedent)?;
        }
        Ok(Decl::Instance(name, args, members, at))
    }

    fn define(&mut self) -> R<Def> {
        let tok = self.lower()?;
        let mut pats = Vec::new();
        while self.starts_pattern() {
            pats.push(self.apattern()?);
        }
        self.take("=")?;
        let body = if self.peek(0).kind == TokKind::Newline {
            self.take_kind(TokKind::Newline)?;
            self.block()?
        } else {
            let e = self.expr()?;
            self.take_kind(TokKind::Newline)?;
            e
        };
        Ok(Def { name: tok.text, pats, body, at: tok.at })
    }

    fn block(&mut self) -> R<usize> {
        self.take_kind(TokKind::Indent)?;
        // (is a let, pattern, where, expression)
        let mut steps: Vec<(bool, usize, At, usize)> = Vec::new();
        while self.peek(0).kind != TokKind::Dedent {
            if self.at_kw("let") && !self.let_in() {
                let tok = self.take("let")?;
                let p = self.pattern()?;
                self.take("=")?;
                let e = self.expr()?;
                steps.push((true, p, tok.at, e));
            } else {
                let at = self.peek(0).at;
                let e = self.expr()?;
                steps.push((false, 0, at, e));
            }
            self.take_kind(TokKind::Newline)?;
        }
        self.take_kind(TokKind::Dedent)?;
        let last = steps[steps.len() - 1].clone();
        if last.0 {
            return refuse(last.2, String::from("a block ends with an expression, not a let"));
        }
        let mut body = last.3;
        for k in (0..steps.len() - 1).rev() {
            let (is_let, p, at, e) = steps[k];
            body = if is_let { self.let_node(p, at, e, body) } else { self.ex(Expr::Seq(e, body), at) };
        }
        Ok(body)
    }

    fn let_in(&self) -> bool {
        let mut depth = 0i32;
        let mut j = self.i;
        while !matches!(self.t[j].kind, TokKind::Newline | TokKind::End) {
            let t = &self.t[j];
            if t.text == "(" || t.text == "{" {
                depth += 1;
            } else if t.text == ")" || t.text == "}" {
                depth -= 1;
            } else if t.text == "in" && t.kind == TokKind::Keyword && depth == 0 {
                return true;
            }
            j += 1;
        }
        false
    }

    fn scheme(&mut self) -> R<Scheme> {
        let start = self.i;
        let (types, pats) = (self.out.types.len(), self.out.pats.len());
        let given = match self.constraints().and_then(|c| self.take("=>").map(|_| c)) {
            Ok(c) => c,
            Err(_) => {
                self.i = start;
                self.out.types.truncate(types);
                self.out.pats.truncate(pats);
                Vec::new()
            }
        };
        let ty = self.type_()?;
        Ok(Scheme { given, ty })
    }

    fn constraints(&mut self) -> R<Vec<Constraint>> {
        if self.at("(") {
            self.take("(")?;
            let mut cons = vec![self.constraint()?];
            while self.at(",") {
                self.take(",")?;
                cons.push(self.constraint()?);
            }
            self.take(")")?;
            return Ok(cons);
        }
        Ok(vec![self.constraint()?])
    }

    fn constraint(&mut self) -> R<Constraint> {
        let tok = self.upper()?;
        let mut args = vec![self.atype()?];
        while self.starts_type() {
            args.push(self.atype()?);
        }
        Ok(Constraint { class: tok.text, args, at: tok.at })
    }

    fn type_(&mut self) -> R<usize> {
        let left = self.btype()?;
        if self.at("->") {
            let at = self.take("->")?.at;
            let mut ability = None;
            if self.at("{") {
                self.take("{")?;
                if self.at("}") {
                    return refuse(self.peek(0).at, String::from("expected at least one ability"));
                }
                let mut names = Vec::new();
                loop {
                    let name = self.upper()?;
                    if names.contains(&name.text) {
                        return refuse(name.at, format!("duplicate ability {}", name.text));
                    }
                    names.push(name.text);
                    if !self.at(",") {
                        break;
                    }
                    self.take(",")?;
                }
                ability = Some(names.join(", "));
                self.take("}")?;
            }
            let right = self.type_()?;
            return Ok(self.ty(TySyn::Fun(left, right, ability), at));
        }
        Ok(left)
    }

    fn btype(&mut self) -> R<usize> {
        let mut head = self.atype()?;
        while self.starts_type() {
            let arg = self.atype()?;
            let at = self.out.types[arg].1;
            head = self.ty(TySyn::App(head, arg), at);
        }
        Ok(head)
    }

    fn atype(&mut self) -> R<usize> {
        let tok = self.peek(0).clone();
        if self.at("(") {
            self.take("(")?;
            if self.at(")") {
                self.take(")")?;
                return Ok(self.ty(TySyn::Con(String::from("Unit")), tok.at));
            }
            let t = self.type_()?;
            self.take(")")?;
            return Ok(t);
        }
        let tok = self.take_kind(TokKind::Name)?;
        let upper = tok.text.chars().next().unwrap_or(' ').is_uppercase();
        Ok(self.ty(if upper { TySyn::Con(tok.text) } else { TySyn::Var(tok.text) }, tok.at))
    }

    fn expr(&mut self) -> R<usize> {
        let tok = self.peek(0).clone();
        if self.at("\\") {
            self.take("\\")?;
            let mut pats = vec![self.apattern()?];
            while self.starts_pattern() {
                pats.push(self.apattern()?);
            }
            self.take("->")?;
            let mut body = self.expr()?;
            if pats.iter().any(|&p| !matches!(self.out.pats[p].0, Pat::Var(_) | Pat::Wild)) {
                return Ok(self.ex(Expr::PLam(pats, body), tok.at));
            }
            for &p in pats.iter().rev() {
                let (pat, at) = self.out.pats[p].clone();
                let name = if let Pat::Var(n) = pat { n } else { String::from("_") };
                body = self.ex(Expr::Lam(name, body), at);
            }
            return Ok(body);
        }
        if self.at_kw("let") {
            let at = self.take("let")?.at;
            let p = self.pattern()?;
            self.take("=")?;
            let value = self.expr()?;
            self.take("in")?;
            let body = self.expr()?;
            return Ok(self.let_node(p, at, value, body));
        }
        if self.at_kw("if") {
            self.take("if")?;
            let c = self.expr()?;
            self.take("then")?;
            let a = self.expr()?;
            self.take("else")?;
            let b = self.expr()?;
            return Ok(self.ex(Expr::If(c, a, b), tok.at));
        }
        if self.at_kw("match") {
            self.take("match")?;
            let scrut = self.expr()?;
            self.take("with")?;
            let mut arms = Vec::new();
            let layout = self.peek(0).kind == TokKind::Newline;
            if layout {
                self.take_kind(TokKind::Newline)?;
                self.take_kind(TokKind::Indent)?;
            }
            while self.at("|") {
                self.take("|")?;
                let pat = self.pattern()?;
                let mut guard = None;
                if self.at_kw("if") {
                    self.take("if")?;
                    guard = Some(self.expr()?);
                }
                self.take("->")?;
                let body = self.expr()?;
                arms.push(Arm { pat, guard, body });
                if layout {
                    self.take_kind(TokKind::Newline)?;
                }
            }
            if layout {
                self.take_kind(TokKind::Dedent)?;
                self.i -= 1;
                let at = self.t[self.i].at;
                self.t[self.i] = Tok { kind: TokKind::Newline, text: String::new(), at };
            }
            if arms.is_empty() {
                return refuse(tok.at, String::from("a match needs at least one arm"));
            }
            return Ok(self.ex(Expr::Match(scrut, arms), tok.at));
        }
        self.compare()
    }

    fn binary(&mut self, op: Tok, left: usize, right: usize) -> usize {
        self.ex(Expr::Op(op.text, left, right), op.at)
    }
    fn compare(&mut self) -> R<usize> {
        let left = self.additive()?;
        if self.at("==") || self.at("<") {
            let op = self.peek(0).clone();
            self.i += 1;
            let right = self.additive()?;
            return Ok(self.binary(op, left, right));
        }
        Ok(left)
    }
    fn additive(&mut self) -> R<usize> {
        let mut left = self.multiplicative()?;
        while self.at("+") || self.at("-") || self.at("++") {
            let op = self.peek(0).clone();
            self.i += 1;
            let right = self.multiplicative()?;
            left = self.binary(op, left, right);
        }
        Ok(left)
    }
    fn multiplicative(&mut self) -> R<usize> {
        let mut left = self.application()?;
        while self.at("*") {
            let op = self.peek(0).clone();
            self.i += 1;
            let right = self.application()?;
            left = self.binary(op, left, right);
        }
        Ok(left)
    }
    fn application(&mut self) -> R<usize> {
        let head = self.aexpr()?;
        let mut args = Vec::new();
        while matches!(self.peek(0).kind, TokKind::Name | TokKind::Number | TokKind::Text) || self.at("(") {
            args.push(self.aexpr()?);
        }
        if args.is_empty() {
            return Ok(head);
        }
        let at = self.out.exprs[head].1;
        Ok(self.ex(Expr::App(head, args), at))
    }
    fn aexpr(&mut self) -> R<usize> {
        let tok = self.peek(0).clone();
        if tok.kind == TokKind::Number {
            self.i += 1;
            return match nat(&tok.text) {
                Some(n) => Ok(self.ex(Expr::Nat(n), tok.at)),
                None => refuse(tok.at, String::from("a Nat is below 2^64")),
            };
        }
        if tok.kind == TokKind::Text {
            self.i += 1;
            return Ok(self.ex(Expr::Text(unescape(&tok.text)), tok.at));
        }
        if self.at("(") {
            self.take("(")?;
            if self.at(")") {
                self.take(")")?;
                return Ok(self.ex(Expr::Unit, tok.at));
            }
            let e = self.expr()?;
            self.take(")")?;
            return Ok(e);
        }
        let tok = self.take_kind(TokKind::Name)?;
        if tok.text == "True" || tok.text == "False" {
            return Ok(self.ex(Expr::Bool(tok.text == "True"), tok.at));
        }
        let upper = tok.text.chars().next().unwrap_or(' ').is_uppercase();
        Ok(self.ex(if upper { Expr::Con(tok.text) } else { Expr::Var(tok.text) }, tok.at))
    }

    fn let_node(&mut self, p: usize, at: At, value: usize, body: usize) -> usize {
        let (pat, pat_at) = self.out.pats[p].clone();
        match pat {
            Pat::Var(name) => self.ex(Expr::Let(name, value, body), pat_at),
            Pat::Wild => self.ex(Expr::Let(String::from("_"), value, body), pat_at),
            _ => self.ex(Expr::PLet(p, value, body), at),
        }
    }

    fn pattern(&mut self) -> R<usize> {
        let first = self.cpattern()?;
        let mut alts = vec![first];
        while self.at("|") && self.peek(1).kind != TokKind::Newline {
            self.take("|")?;
            alts.push(self.cpattern()?);
        }
        if alts.len() == 1 {
            return Ok(first);
        }
        let at = self.out.pats[first].1;
        Ok(self.pat(Pat::Or(alts), at))
    }
    fn cpattern(&mut self) -> R<usize> {
        let tok = self.peek(0).clone();
        if tok.kind == TokKind::Name && tok.text.chars().next().unwrap_or(' ').is_uppercase() {
            self.i += 1;
            let mut args = Vec::new();
            while self.starts_pattern() {
                args.push(self.apattern()?);
            }
            return self.con(tok, args);
        }
        self.apattern()
    }
    fn con(&mut self, tok: Tok, args: Vec<usize>) -> R<usize> {
        if (tok.text == "True" || tok.text == "False") && !args.is_empty() {
            return refuse(tok.at, format!("{} has no fields", tok.text));
        }
        Ok(self.pat(Pat::Con(tok.text, args), tok.at))
    }
    fn apattern(&mut self) -> R<usize> {
        let tok = self.peek(0).clone();
        if tok.kind == TokKind::Number {
            self.i += 1;
            return match nat(&tok.text) {
                Some(n) => Ok(self.pat(Pat::Lit(Lit::Nat(n)), tok.at)),
                None => refuse(tok.at, String::from("a Nat is below 2^64")),
            };
        }
        if tok.kind == TokKind::Text {
            self.i += 1;
            return Ok(self.pat(Pat::Lit(Lit::Text(unescape(&tok.text))), tok.at));
        }
        if self.at("(") {
            self.take("(")?;
            if self.at(")") {
                self.take(")")?;
                return Ok(self.pat(Pat::Con(String::from("()"), Vec::new()), tok.at));
            }
            let mut p = self.pattern()?;
            while self.at("|") {
                self.take("|")?;
                let next = self.cpattern()?;
                let (old, at) = self.out.pats[p].clone();
                let mut alts = if let Pat::Or(a) = old { a } else { vec![p] };
                alts.push(next);
                p = self.pat(Pat::Or(alts), at);
            }
            self.take(")")?;
            return Ok(p);
        }
        let tok = self.take_kind(TokKind::Name)?;
        if tok.text.chars().next().unwrap_or(' ').is_uppercase() {
            return self.con(tok, Vec::new());
        }
        if tok.text == "_" {
            return Ok(self.pat(Pat::Wild, tok.at));
        }
        if self.at("@") {
            self.take("@")?;
            let inner = self.apattern()?;
            return Ok(self.pat(Pat::As(tok.text, inner), tok.at));
        }
        Ok(self.pat(Pat::Var(tok.text), tok.at))
    }
}

/// Parse a whole file, or say where the first mistake is.
pub fn parse(text: &str) -> Result<Program, Refusal> {
    let mut p = Parser::new(lex(text)?);
    p.program()?;
    Ok(p.out)
}

// ---------------------------------------------------------------- one line per node, for comparisons

fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
/// Where the fork's printer puts a refusal: bytes in one file of the compilation, its end, or the whole program.
/// The standard library and the application stay apart, so a mistake in the library is never shown as the user's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    /// The first byte of the character at the refusal and its length in bytes (0 past the end of its line).
    Bytes { file: u16, library: bool, start: u32, len: u32 },
    /// The file ended where more was expected: an empty range at its last byte.
    End { file: u16, library: bool, start: u32 },
    /// A refusal about the program as a whole, such as no main; it has no place in any file.
    Program,
}

/// Turns a line and column counted in characters into bytes of the same text, reading line ends as the lexer
/// does: a line ends at \n, \r\n or a lone \r. `files` holds each file's text and whether it is the standard
/// library, in the order they were given to the checker. `None` is a refusal about the whole program.
pub fn place(at: Option<At>, files: &[(&str, bool)]) -> Place {
    let Some(at) = at else { return Place::Program };
    let Some(&(text, library)) = files.get(at.file as usize) else { return Place::Program };
    if at.line == 0 {
        return Place::End { file: at.file, library, start: text.len() as u32 };
    }
    let bytes = text.as_bytes();
    let mut start = 0usize;
    let mut line = 1u32;
    while line < at.line && start < bytes.len() {
        if bytes[start] == b'\n' || bytes[start] == b'\r' {
            if bytes[start] == b'\r' && start + 1 < bytes.len() && bytes[start + 1] == b'\n' {
                start += 1;
            }
            line += 1;
        }
        start += 1;
    }
    let rest = &text[start..];
    let end = rest.find(|c| c == '\n' || c == '\r').unwrap_or(rest.len());
    let mut chars = rest[..end].char_indices().skip(at.col.saturating_sub(1) as usize);
    let (offset, len) = match chars.next() {
        Some((i, c)) => (i, c.len_utf8()),
        None => (end, 0),
    };
    Place::Bytes { file: at.file, library, start: (start + offset) as u32, len: len as u32 }
}

pub fn where_(at: At) -> String {
    if at.line == 0 { String::from("end") } else { format!("{}:{}", at.line, at.col) }
}
impl Program {
    pub fn show_type(&self, t: usize) -> String {
        let (ty, at) = &self.types[t];
        let w = where_(*at);
        match ty {
            TySyn::Con(n) => format!("(con {n}@{w})"),
            TySyn::Var(n) => format!("(var {n}@{w})"),
            TySyn::App(a, b) => format!("(app {} {}@{w})", self.show_type(*a), self.show_type(*b)),
            TySyn::Fun(a, b, ab) => format!("(fun {} {} {}@{w})", self.show_type(*a), self.show_type(*b), ab.clone().unwrap_or(String::from("-"))),
        }
    }
    pub fn show_kind(&self, k: usize) -> String {
        match &self.kinds[k] {
            KindSyn::Type => String::from("Type"),
            KindSyn::Arrow(a, b) => format!("(-> {} {})", self.show_kind(*a), self.show_kind(*b)),
        }
    }
    pub fn show_scheme(&self, s: &Scheme) -> String {
        let given: Vec<String> = s.given.iter().map(|c| {
            let args: Vec<String> = c.args.iter().map(|&a| self.show_type(a)).collect();
            format!("({} {}@{})", c.class, args.join(" "), where_(c.at))
        }).collect();
        format!("(scheme ({}) {})", given.join(" "), self.show_type(s.ty))
    }
    pub fn show_pat(&self, p: usize) -> String {
        let (pat, at) = &self.pats[p];
        let w = where_(*at);
        let all = |ps: &Vec<usize>| ps.iter().map(|&x| self.show_pat(x)).collect::<Vec<_>>().join(" ");
        match pat {
            Pat::Var(n) => format!("(var {n}@{w})"),
            Pat::Wild => format!("(_@{w})"),
            Pat::Lit(Lit::Nat(n)) => format!("(lit {n}@{w})"),
            Pat::Lit(Lit::Text(s)) => format!("(lit {}@{w})", quoted(s)),
            Pat::Con(n, ps) => format!("(con {n} [{}]@{w})", all(ps)),
            Pat::As(n, q) => format!("(as {n} {}@{w})", self.show_pat(*q)),
            Pat::Or(ps) => format!("(or [{}]@{w})", all(ps)),
        }
    }
    pub fn show_expr(&self, e: usize) -> String {
        let (ex, at) = &self.exprs[e];
        let w = where_(*at);
        let s = |x: usize| self.show_expr(x);
        match ex {
            Expr::Nat(n) => format!("(nat {n}@{w})"),
            Expr::Text(t) => format!("(text {}@{w})", quoted(t)),
            Expr::Bool(b) => format!("(bool {b}@{w})"),
            Expr::Unit => format!("(unit@{w})"),
            Expr::Var(n) => format!("(var {n}@{w})"),
            Expr::Con(n) => format!("(con {n}@{w})"),
            Expr::App(h, args) => format!("(app {} [{}]@{w})", s(*h), args.iter().map(|&a| s(a)).collect::<Vec<_>>().join(" ")),
            Expr::Op(op, l, r) => format!("(op {op} {} {}@{w})", s(*l), s(*r)),
            Expr::Lam(n, b) => format!("(lam {n} {}@{w})", s(*b)),
            Expr::PLam(ps, b) => format!("(plam [{}] {}@{w})", ps.iter().map(|&p| self.show_pat(p)).collect::<Vec<_>>().join(" "), s(*b)),
            Expr::Let(n, v, b) => format!("(let {n} {} {}@{w})", s(*v), s(*b)),
            Expr::PLet(p, v, b) => format!("(plet {} {} {}@{w})", self.show_pat(*p), s(*v), s(*b)),
            Expr::If(c, a, b) => format!("(if {} {} {}@{w})", s(*c), s(*a), s(*b)),
            Expr::Match(x, arms) => format!("(match {} [{}]@{w})", s(*x), arms.iter().map(|a| format!("(arm {} {} {})", self.show_pat(a.pat), a.guard.map(s).unwrap_or(String::from("-")), s(a.body))).collect::<Vec<_>>().join(" ")),
            Expr::Seq(a, b) => format!("(seq {} {}@{w})", s(*a), s(*b)),
        }
    }
    fn show_def(&self, d: &Def) -> String {
        format!("(def {} [{}] {}@{})", d.name, d.pats.iter().map(|&p| self.show_pat(p)).collect::<Vec<_>>().join(" "), self.show_expr(d.body), where_(d.at))
    }
    /// Every declaration on its own line.
    pub fn show(&self) -> String {
        let mut out = String::new();
        for d in &self.decls {
            let line = match d {
                Decl::Sig(n, s, at) => format!("(sig {n} {}@{})", self.show_scheme(s), where_(*at)),
                Decl::Data(n, ps, cs, at) => format!("(data {n} [{}] [{}]@{})", ps.join(" "),
                    cs.iter().map(|c| format!("(ctor {} [{}]@{})", c.name, c.fields.iter().map(|&f| self.show_type(f)).collect::<Vec<_>>().join(" "), where_(c.at))).collect::<Vec<_>>().join(" "), where_(*at)),
                Decl::Class(n, ps, sup, ms, at) => format!("(class {n} [{}] [{}] [{}]@{})",
                    ps.iter().map(|(v, k)| format!("({v} {})", self.show_kind(*k))).collect::<Vec<_>>().join(" "), sup.join(" "),
                    ms.iter().map(|m| format!("(method {} {}@{})", m.name, self.show_scheme(&m.scheme), where_(m.at))).collect::<Vec<_>>().join(" "), where_(*at)),
                Decl::Instance(n, args, ms, at) => format!("(instance {n} [{}] [{}]@{})",
                    args.iter().map(|&a| self.show_type(a)).collect::<Vec<_>>().join(" "), ms.iter().map(|m| self.show_def(m)).collect::<Vec<_>>().join(" "), where_(*at)),
                Decl::Def(d) => self.show_def(d),
            };
            out.push_str(&line);
            out.push('\n');
        }
        out
    }
}

/// The names a source declares at its top level: definitions, data types and their constructors, classes
/// and their methods. A word that starts no identifier (comments, instance headers) adds nothing.
pub fn top_names(source: &str) -> Vec<String> {
    let word = |s: &str| -> String { s.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '\'').collect() };
    let mut names = Vec::new();
    let mut in_class = false;
    for line in source.lines() {
        if line.trim_start().starts_with("--") || line.trim().is_empty() {
            continue;
        }
        if line.starts_with(char::is_whitespace) {
            let w = word(line.trim_start());
            if in_class && !w.is_empty() && line.trim_start()[w.len()..].trim_start().starts_with(':') {
                names.push(w);
            }
            continue;
        }
        in_class = false;
        if let Some(rest) = line.strip_prefix("data ") {
            names.push(word(rest.trim_start()));
            if let Some((_, ctors)) = rest.split_once('=') {
                names.extend(ctors.split('|').map(|k| word(k.trim_start())).filter(|k| !k.is_empty()));
            }
        } else if let Some(rest) = line.strip_prefix("class ") {
            in_class = true;
            names.push(word(rest.trim_start()));
        } else if !line.starts_with("instance ") && !line.starts_with("import ") {
            let w = word(line);
            if !w.is_empty() {
                names.push(w);
            }
        }
    }
    names
}

/// Whether a source declares this name at its top level.
pub fn declares(source: &str, name: &str) -> bool {
    top_names(source).iter().any(|n| n == name)
}

/// Programs in several files. A file is a module, named by its path from the program's folder:
///
/// ```text
/// export (Token(..), lex)                       -- what other files may use; Token alone hides its constructors
/// import text.chars (Char(..), isDigit as digit) -- text/chars.gh
/// ```
///
/// Both stand at the top of the file, before any declaration. The checker still sees one program: every
/// name an imported file declares becomes a generated one, on the parsed tree, so places never move; a
/// name that was not imported is unknown. Instances belong to the whole program, one for each class and
/// type. A file nobody imports keeps its names, so programs of one file are checked as before.
pub mod modules {
    use super::{At, Decl, Expr, Pat, Program, Refusal, TySyn};
    use std::collections::{BTreeMap, BTreeSet};

    type File = (String, String, bool);

    /// The path of a file a search adds after the program to type its stand-ins. It is outside the program:
    /// it may use the generated names, takes no part in choosing them, and every file may use what it declares.
    pub const STAND_IN: &str = "<hole>.gh";

    /// The folder modules are found from: that of the program, the last file but for stand-ins.
    fn root(files: &[File]) -> &str {
        files.iter().rev().find(|f| f.0 != STAND_IN).map_or("", |f| folder(&f.0))
    }

    /// One name in an export or import list: `Token(..)` is all, `lex as scan` renames.
    struct Item {
        name: String,
        all: bool,
        rename: Option<String>,
        at: At,
    }

    struct Import {
        module: String,
        items: Vec<Item>,
        at: At,
    }

    #[derive(Default)]
    struct Header {
        exports: Option<Vec<Item>>,
        imports: Vec<Import>,
        /// Lines of the file the header takes, which the lexer must not read.
        lines: usize,
    }

    fn refuse<T>(at: At, message: String) -> Result<T, Refusal> {
        Err(Refusal { at, message })
    }

    fn name_char(c: char) -> bool {
        c.is_ascii_alphanumeric() || c == '_' || c == '\''
    }

    fn capital(name: &str) -> bool {
        name.chars().next().map_or(false, |c| c.is_ascii_uppercase())
    }

    /// The lines of a text without their ends, broken where the lexer breaks them.
    fn lines(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut line = String::new();
        let mut last = '\0';
        for c in text.chars() {
            if c == '\n' && last == '\r' {
            } else if c == '\n' || c == '\r' {
                out.push(line);
                line = String::new();
            } else {
                line.push(c);
            }
            last = c;
        }
        out.push(line);
        out
    }

    struct Word {
        text: String,
        at: At,
    }

    /// Words of one header clause: names (with dots, for a module) and single symbols.
    fn header_words(line: &str, number: usize, file: u16, out: &mut Vec<Word>) {
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == ' ' || c == '\t' {
                i += 1;
                continue;
            }
            if c == '-' && i + 1 < chars.len() && chars[i + 1] == '-' {
                break;
            }
            let start = i;
            if name_char(c) {
                while i < chars.len() && (name_char(chars[i]) || (chars[i] == '.' && i + 1 < chars.len() && name_char(chars[i + 1]))) {
                    i += 1;
                }
            } else if c == '.' && i + 1 < chars.len() && chars[i + 1] == '.' {
                i += 2;
            } else {
                i += 1;
            }
            out.push(Word { text: chars[start..i].iter().collect(), at: At { line: number as u32, col: start as u32 + 1, file } });
        }
    }

    /// The export and import clauses at the top of a file. A definition that happens to be called `import`
    /// or `export` is not one: a clause ends with its closing bracket, a definition goes on with `=`.
    fn header(text: &str, file: u16) -> Result<Header, Refusal> {
        let lines = lines(text);
        let mut out = Header::default();
        let mut i = 0;
        while i < lines.len() {
            let code = lines[i].trim();
            if code.is_empty() || code.starts_with("--") {
                i += 1;
                continue;
            }
            let first = lines[i].split(|c: char| !name_char(c)).next().unwrap_or("");
            if first != "import" && first != "export" {
                break;
            }
            // The clause runs to the bracket that closes its list.
            let mut words = Vec::new();
            let mut end = i;
            let mut depth;
            loop {
                header_words(&lines[end], end + 1, file, &mut words);
                depth = 0i32;
                for w in &words {
                    depth += if w.text == "(" { 1 } else if w.text == ")" { -1 } else { 0 };
                }
                end += 1;
                if depth <= 0 || end >= lines.len() {
                    break;
                }
            }
            if words.iter().any(|w| w.text == "=" || w.text == ":") {
                break;
            }
            let at = words[0].at;
            let mut k = 1;
            let mut module = String::new();
            if first == "import" {
                let named = words.get(k).map_or(false, |w| w.text.split('.').all(|p| p.chars().next().map_or(false, |c| c.is_ascii_lowercase())));
                if !named {
                    return refuse(at, String::from("import needs a module, such as import text.chars (isDigit) for text/chars.gh"));
                }
                module = words[k].text.clone();
                k += 1;
            }
            if words.get(k).map_or(true, |w| w.text != "(") {
                return refuse(at, format!("say which names: {} (name, Type(..))", if first == "import" { format!("import {module}") } else { String::from("export") }));
            }
            if depth != 0 || words[words.len() - 1].text != ")" {
                return refuse(at, format!("this {first} list is not closed"));
            }
            let items = items(&words[k + 1..words.len() - 1], first == "import", at)?;
            if first == "import" {
                out.imports.push(Import { module, items, at });
            } else if out.exports.is_some() {
                return refuse(at, String::from("a file has one export list"));
            } else {
                out.exports = Some(items);
            }
            i = end;
            out.lines = end;
        }
        Ok(out)
    }

    fn items(words: &[Word], import: bool, at: At) -> Result<Vec<Item>, Refusal> {
        let mut out: Vec<Item> = Vec::new();
        let text = |k: usize| words.get(k).map_or("", |w| w.text.as_str());
        let mut k = 0;
        while k < words.len() {
            let name = words[k].text.clone();
            let here = words[k].at;
            if !name.chars().all(name_char) || name.chars().next().map_or(true, |c| c.is_ascii_digit()) {
                return refuse(here, format!("expected a name in this list, found {name}"));
            }
            k += 1;
            let all = text(k) == "(";
            if all {
                if text(k + 1) != ".." || text(k + 2) != ")" || !capital(&name) {
                    return refuse(here, format!("write {name}(..) to include every constructor or method"));
                }
                k += 3;
            }
            let mut rename = None;
            if text(k) == "as" && import {
                let new = text(k + 1).to_string();
                if new.is_empty() || !new.chars().all(name_char) || capital(&new) != capital(&name) {
                    return refuse(here, format!("{name} as needs a name of the same kind"));
                }
                rename = Some(new);
                k += 2;
            }
            if k < words.len() {
                if text(k) != "," {
                    return refuse(words[k].at, format!("expected , or ) in this list, found {}", words[k].text));
                }
                k += 1;
            }
            if out.iter().any(|x| x.name == name) {
                return refuse(here, format!("{name} is in this list twice"));
            }
            out.push(Item { name, all, rename, at: here });
        }
        if out.is_empty() {
            return refuse(at, String::from("this list names nothing"));
        }
        Ok(out)
    }

    /// Whether the file starts with an export or import list (a malformed one counts: it must be refused).
    pub fn has_header(text: &str) -> bool {
        header(text, 0).map_or(true, |h| h.lines > 0)
    }

    /// Whether the file is only a module of some program: it has an export list and no main.
    pub fn only_module(text: &str) -> bool {
        header(text, 0).map_or(false, |h| h.exports.is_some()) && !super::declares(text, "main")
    }

    /// The line, from 0, where the file imports the module kept at `path`, a path from the program's folder.
    pub fn import_line(text: &str, path: &str) -> Option<u32> {
        let h = header(text, 0).ok()?;
        h.imports.iter().find(|m| path_of("", &m.module) == path).map(|m| m.at.line - 1)
    }

    /// The text as the lexer should read it: header lines blank, every other line at its place.
    pub fn body(text: &str, file: u16) -> Result<String, Refusal> {
        let h = header(text, file)?;
        if h.lines == 0 {
            return Ok(text.to_string());
        }
        let all = lines(text);
        let mut out = "\n".repeat(h.lines);
        out.push_str(&all[h.lines.min(all.len())..].join("\n"));
        Ok(out)
    }

    fn folder(path: &str) -> &str {
        path.rfind('/').map_or("", |i| &path[..i + 1])
    }

    fn path_of(root: &str, module: &str) -> String {
        format!("{root}{}.gh", module.replace('.', "/"))
    }

    /// The files a program needs, each after the files it imports and the program last, or a refusal with
    /// the files read so far. `read` gives a file's text by path; modules are found from the program's folder.
    pub fn load<F>(path: &str, text: String, first: u16, read: F) -> Result<Vec<(String, String)>, (Refusal, Vec<(String, String)>)>
    where F: FnMut(&str) -> Result<String, String> {
        load_from(folder(path), path, text, first, read)
    }

    /// As `load`, for a file that is itself a module of a program in the folder `root` (ending in /, or empty).
    pub fn load_from<F>(root: &str, path: &str, text: String, first: u16, mut read: F) -> Result<Vec<(String, String)>, (Refusal, Vec<(String, String)>)>
    where F: FnMut(&str) -> Result<String, String> {
        let root = root.to_string();
        // Reading order gives provisional numbers; places in refusals use them, so the list goes back with one.
        let mut files: Vec<(String, String)> = vec![(path.to_string(), text)];
        let mut done: Vec<usize> = Vec::new();
        let mut open: Vec<(usize, Vec<Import>, usize)> = Vec::new();
        match header(&files[0].1, first) {
            Ok(h) => open.push((0, h.imports, 0)),
            Err(r) => return Err((r, files)),
        }
        while let Some((file, imports, next)) = open.pop() {
            if next >= imports.len() {
                done.push(file);
                continue;
            }
            let at = imports[next].at;
            let module = imports[next].module.clone();
            let wanted = path_of(&root, &module);
            open.push((file, imports, next + 1));
            if let Some(known) = files.iter().position(|f| f.0 == wanted) {
                if let Some(start) = open.iter().position(|o| o.0 == known) {
                    let mut names: Vec<&str> = open[start..].iter().map(|o| files[o.0].0[root.len()..].trim_end_matches(".gh")).collect();
                    names.push(names[0]);
                    let names: Vec<String> = names.iter().map(|n| n.replace('/', ".")).collect();
                    return Err((Refusal { at, message: format!("files import each other in a circle: {}", names.join(" imports ")) }, files));
                }
                continue;
            }
            let text = match read(&wanted) {
                Ok(t) => t,
                Err(_) => return Err((Refusal { at, message: format!("no module {module}: there is no readable file {wanted}") }, files)),
            };
            let number = files.len();
            files.push((wanted, text));
            match header(&files[number].1, first + number as u16) {
                Ok(h) => open.push((number, h.imports, 0)),
                Err(r) => return Err((r, files)),
            }
        }
        let mut out = Vec::new();
        for f in done {
            out.push(files[f].clone());
        }
        Ok(out)
    }

    /// Names of one file, by what they stand for: types and classes, constructors, values and methods.
    #[derive(Clone, Default)]
    struct Names {
        types: BTreeMap<String, String>,
        ctors: BTreeMap<String, String>,
        values: BTreeMap<String, String>,
    }

    /// Where one file's nodes start in the parser's arenas.
    #[derive(Clone, Copy)]
    pub struct Start {
        decls: usize,
        exprs: usize,
        pats: usize,
        types: usize,
    }

    pub fn start(p: &Program) -> Start {
        Start { decls: p.decls.len(), exprs: p.exprs.len(), pats: p.pats.len(), types: p.types.len() }
    }

    /// A start of generated names that no source contains, in either case.
    fn prefix(files: &[File]) -> String {
        let mut pre = String::from("mod");
        while files.iter().any(|f| f.0 != STAND_IN && (f.1.contains(pre.as_str()) || f.1.contains(&format!("M{}", &pre[1..])))) {
            pre.push('z');
        }
        pre
    }

    fn generated(pre: &str, file: usize, name: &str) -> String {
        if capital(name) { format!("M{}{file}_{name}", &pre[1..]) } else { format!("{pre}{file}_{name}") }
    }

    fn declared(p: &Program, from: usize, to: usize) -> Vec<(String, Vec<String>, At)> {
        // Each type or class with its constructors or methods, each value alone.
        let mut out = Vec::new();
        for d in &p.decls[from..to] {
            match d {
                Decl::Data(n, _, cs, at) => out.push((n.clone(), cs.iter().map(|c| c.name.clone()).collect(), *at)),
                Decl::Class(n, _, _, ms, at) => out.push((n.clone(), ms.iter().map(|m| m.name.clone()).collect(), *at)),
                Decl::Sig(n, _, at) => out.push((n.clone(), Vec::new(), *at)),
                Decl::Def(d) => out.push((d.name.clone(), Vec::new(), d.at)),
                Decl::Instance(..) => {}
            }
        }
        out
    }

    fn bind(map: &mut BTreeMap<String, String>, name: &str, target: &str, at: At) -> Result<(), Refusal> {
        if let Some(old) = map.get(name) {
            if old != target {
                return refuse(at, format!("{name} already means something else in this file; import it under another name with as"));
            }
        }
        map.insert(name.to_string(), target.to_string());
        Ok(())
    }

    /// After parsing, give every name an imported file declares its generated one, everywhere it may be used.
    /// `starts` holds where each file's nodes begin, one for each file.
    pub fn resolve(p: &mut Program, files: &[File], starts: &[Start]) -> Result<(), Refusal> {
        let scopes = scopes(p, files, starts)?;
        let end = start(p);
        for (i, names) in scopes.iter().enumerate() {
            if !files[i].2 {
                rename(p, names, starts[i], if i + 1 < starts.len() { starts[i + 1] } else { end });
            }
        }
        Ok(())
    }

    /// What each file calls every name it can use, and names it must not see; empty when no file has a header.
    fn scopes(p: &Program, files: &[File], starts: &[Start]) -> Result<Vec<Names>, Refusal> {
        let mut headers = Vec::new();
        for (i, f) in files.iter().enumerate() {
            headers.push(if f.2 { Header::default() } else { header(&f.1, i as u16)? });
        }
        if headers.iter().all(|h| h.lines == 0) {
            return Ok(Vec::new());
        }
        let root = root(files).to_string();
        let find = |module: &str| files.iter().position(|f| !f.2 && f.0 == path_of(&root, module));
        let mut imported = BTreeSet::new();
        for h in &headers {
            for im in &h.imports {
                match find(&im.module) {
                    Some(k) => { imported.insert(k); }
                    None => return refuse(im.at, format!("no module {}: there is no readable file {}", im.module, path_of(&root, &im.module))),
                }
            }
        }
        let pre = prefix(files);
        let end = start(p);
        let to = |i: usize| if i + 1 < starts.len() { starts[i + 1] } else { end };
        // Constructors and methods of each type and class, by its final name: (as written, final).
        let mut members: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        // What a file nobody imports declares stays as written, and must stay unknown to the modules.
        let mut open: Vec<String> = Vec::new();
        let mut scopes: Vec<Names> = Vec::new();
        for i in 0..files.len() {
            let mut own = Names::default();
            if files[i].2 {
                scopes.push(own);
                continue;
            }
            for (name, parts, _) in declared(p, starts[i].decls, to(i).decls) {
                let full = |n: &str| if imported.contains(&i) { generated(&pre, i, n) } else { n.to_string() };
                if capital(&name) {
                    own.types.insert(name.clone(), full(&name));
                } else {
                    own.values.insert(name.clone(), full(&name));
                }
                for part in &parts {
                    let map = if capital(part) { &mut own.ctors } else { &mut own.values };
                    map.insert(part.clone(), full(part));
                }
                if !imported.contains(&i) && files[i].0 != STAND_IN {
                    open.push(name.clone());
                    open.extend(parts.iter().cloned());
                }
                if capital(&name) {
                    members.insert(full(&name), parts.iter().map(|m| (m.clone(), full(m))).collect());
                }
            }
            scopes.push(own);
        }
        // Files come after what they import, so each import finds a finished scope.
        for i in 0..files.len() {
            for im in &headers[i].imports {
                let from = find(&im.module).unwrap_or(i);
                if from >= i {
                    return refuse(im.at, format!("{} must be read before the file that imports it", im.module));
                }
                let Some(exports) = &headers[from].exports else {
                    return refuse(im.at, format!("{} has no export list, so nothing in it can be imported", im.module));
                };
                for item in &im.items {
                    let Some(given) = exports.iter().find(|e| e.name == item.name) else {
                        return refuse(item.at, format!("{} does not export {}", im.module, item.name));
                    };
                    if item.all && !given.all {
                        return refuse(item.at, format!("{} exports {} without its constructors or methods", im.module, item.name));
                    }
                    let new = item.rename.as_ref().unwrap_or(&item.name);
                    let source = if capital(&item.name) { &scopes[from].types } else { &scopes[from].values };
                    let Some(target) = source.get(&item.name).cloned() else {
                        return refuse(given.at, format!("{} is exported but not declared here", item.name));
                    };
                    if capital(new) {
                        bind(&mut scopes[i].types, new, &target, item.at)?;
                    } else {
                        bind(&mut scopes[i].values, new, &target, item.at)?;
                    }
                    if item.all {
                        for (part, full) in members.get(&target).cloned().unwrap_or_default() {
                            let map = if capital(&part) { &mut scopes[i].ctors } else { &mut scopes[i].values };
                            bind(map, &part, &full, item.at)?;
                        }
                    }
                }
            }
            // An export list is checked where it stands, whether or not anyone imports the name.
            for e in headers[i].exports.iter().flatten() {
                let known = if capital(&e.name) { &scopes[i].types } else { &scopes[i].values };
                let Some(target) = known.get(&e.name) else {
                    return refuse(e.at, format!("{} is exported but not declared here", e.name));
                };
                if e.all {
                    for (part, full) in members.get(target).into_iter().flatten() {
                        let map = if capital(part) { &scopes[i].ctors } else { &scopes[i].values };
                        if map.get(part) != Some(full) {
                            return refuse(e.at, format!("{}(..) cannot be exported: {part} was not imported here", e.name));
                        }
                    }
                }
            }
        }
        for i in 0..files.len() {
            if files[i].2 || !imported.contains(&i) {
                continue;
            }
            let names = &mut scopes[i];
            for n in &open {
                let hidden = generated(&pre, files.len(), n);
                if capital(n) {
                    names.types.entry(n.clone()).or_insert(hidden.clone());
                    names.ctors.entry(n.clone()).or_insert(hidden);
                } else {
                    names.values.entry(n.clone()).or_insert(hidden);
                }
            }
        }
        Ok(scopes)
    }

    /// The names of one file of a program, as that file writes them.
    pub struct View {
        names: Names,
        generated: (String, String),
    }

    impl View {
        /// None when no file has an export or import list, so every name is as written, or the files cannot be read.
        /// `prepare` readies each file's words for the parser as the checker does.
        pub fn of(files: &[File], file: usize, prepare: fn(Vec<super::Tok>) -> Vec<super::Tok>) -> Option<View> {
            let mut parser = super::Parser::new(Vec::new());
            let mut starts = Vec::new();
            for (i, (_, text, is_std)) in files.iter().enumerate() {
                starts.push(start(&parser.out));
                let toks = if *is_std {
                    super::lex_file(text, i as u16).ok()?
                } else {
                    prepare(super::lex_file(&body(text, i as u16).ok()?, i as u16).ok()?)
                };
                parser.restart(toks);
                parser.program().ok()?;
            }
            let mut all = scopes(&parser.out, files, &starts).ok()?;
            if all.is_empty() {
                return None;
            }
            let pre = prefix(files);
            let upper = format!("M{}", &pre[1..]);
            Some(View { names: all.swap_remove(file), generated: (pre, upper) })
        }

        /// The values the file can use by a name of its own files: (as written, as the checker has it).
        pub fn values(&self) -> Vec<(String, String)> {
            self.names.values.iter().map(|(w, full)| (w.clone(), full.clone())).collect()
        }

        /// How the file writes the value the checker calls `full`; None when it cannot, for want of an import
        /// or because the name means something else there.
        pub fn value(&self, full: &str) -> Option<String> {
            if let Some((w, _)) = self.names.values.iter().find(|(_, f)| f.as_str() == full) {
                return Some(w.clone());
            }
            let free = !self.names.values.contains_key(full) && !full.starts_with(self.generated.0.as_str());
            if free { Some(full.to_string()) } else { None }
        }

        /// A type or expression with each name the file has written its way, and any other left as it is.
        pub fn written(&self, text: &str) -> String {
            let mut out = String::new();
            let mut rest = text;
            while let Some(c) = rest.chars().next() {
                let length = if name_char(c) { rest.find(|c: char| !name_char(c)).unwrap_or(rest.len()) } else { c.len_utf8() };
                let word = &rest[..length];
                let ours = word.starts_with(self.generated.0.as_str()) || word.starts_with(self.generated.1.as_str());
                let map = if capital(word) { &self.names.types } else { &self.names.values };
                match map.iter().find(|(_, full)| ours && full.as_str() == word) {
                    Some((w, _)) => out.push_str(w),
                    None => out.push_str(word),
                }
                rest = &rest[length..];
            }
            out
        }
    }

    fn put(map: &BTreeMap<String, String>, name: &mut String) {
        if let Some(new) = map.get(name.as_str()) {
            *name = new.clone();
        }
    }

    /// Every use in one file. A local that shares a renamed name is renamed with it, binder and uses alike,
    /// so it still hides the global one exactly where it did.
    fn rename(p: &mut Program, names: &Names, from: Start, to: Start) {
        for (t, _) in &mut p.types[from.types..to.types] {
            if let TySyn::Con(n) = t {
                put(&names.types, n);
            }
        }
        for (e, _) in &mut p.exprs[from.exprs..to.exprs] {
            match e {
                Expr::Var(n) | Expr::Lam(n, _) | Expr::Let(n, _, _) => put(&names.values, n),
                Expr::Con(n) => put(&names.ctors, n),
                _ => {}
            }
        }
        for (x, _) in &mut p.pats[from.pats..to.pats] {
            match x {
                Pat::Var(n) | Pat::As(n, _) => put(&names.values, n),
                Pat::Con(n, _) => put(&names.ctors, n),
                _ => {}
            }
        }
        for d in &mut p.decls[from.decls..to.decls] {
            match d {
                Decl::Sig(n, s, _) => {
                    put(&names.values, n);
                    s.given.iter_mut().for_each(|c| put(&names.types, &mut c.class));
                }
                Decl::Data(n, _, cs, _) => {
                    put(&names.types, n);
                    cs.iter_mut().for_each(|c| put(&names.ctors, &mut c.name));
                }
                Decl::Class(n, _, supers, ms, _) => {
                    put(&names.types, n);
                    supers.iter_mut().for_each(|s| put(&names.types, s));
                    for m in ms.iter_mut() {
                        put(&names.values, &mut m.name);
                        m.scheme.given.iter_mut().for_each(|c| put(&names.types, &mut c.class));
                    }
                }
                Decl::Instance(n, _, ms, _) => {
                    put(&names.types, n);
                    ms.iter_mut().for_each(|m| put(&names.values, &mut m.name));
                }
                Decl::Def(d) => put(&names.values, &mut d.name),
            }
        }
    }

    /// A message with generated names as the files write them, `module.name` when two files declare it.
    pub fn shown(files: &[File], message: &str) -> String {
        if files.iter().all(|f| f.2 || !has_header(&f.1)) {
            return message.to_string();
        }
        let pre = prefix(files);
        let upper = format!("M{}", &pre[1..]);
        let root = root(files).len();
        let mut out = String::new();
        let mut rest = message;
        loop {
            let next = match (rest.find(pre.as_str()), rest.find(upper.as_str())) {
                (Some(a), Some(b)) => a.min(b),
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => break,
            };
            let tail = &rest[next + pre.len()..];
            let digits = tail.len() - tail.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            let file = tail[..digits].parse::<usize>().ok().filter(|_| tail[digits..].starts_with('_'));
            out.push_str(&rest[..next]);
            let Some(file) = file else {
                out.push_str(&rest[next..next + pre.len()]);
                rest = tail;
                continue;
            };
            rest = &tail[digits + 1..];
            let length = rest.find(|c: char| !name_char(c)).unwrap_or(rest.len());
            let name = &rest[..length];
            let twice = files.iter().filter(|f| !f.2 && super::declares(&f.1, name)).count() > 1;
            if twice && file < files.len() {
                out.push_str(&files[file].0[root..].trim_end_matches(".gh").replace('/', "."));
                out.push('.');
            }
        }
        out.push_str(rest);
        out
    }
}
