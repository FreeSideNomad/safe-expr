//! Lexer + Pratt parser. Produces an untyped AST; names are resolved later by the compiler.
use super::Error;
use rust_decimal::Decimal;
use std::str::FromStr;

/// Maximum nesting (parentheses, unary chains, call/index arguments).
pub const MAX_DEPTH: usize = 64;
/// Maximum height of the resulting tree (bounds evaluator recursion).
pub const MAX_HEIGHT: usize = 256;
/// Maximum byte length of source accepted by the parser.
pub const MAX_LEN: usize = 8192;

/// Parse a plain decimal literal (`[ws][-]digits[.digits][ws]`) within `MAX_LEN` (8192 bytes).
///
/// Returns `None` for expressions, empty/oversize inputs, or non-strict forms such as `+1`, `.5`,
/// `1.`, underscores, or scientific notation so callers can fall back to full compilation.
pub fn parse_decimal_literal(src: &str) -> Option<Decimal> {
    if src.len() > MAX_LEN {
        return None;
    }
    let s = src.trim_matches(|c: char| c.is_ascii_whitespace());
    let digits = s.strip_prefix('-').unwrap_or(s);
    let valid = match digits.split_once('.') {
        Some((int, frac)) => {
            !int.is_empty()
                && !frac.is_empty()
                && int.bytes().all(|b| b.is_ascii_digit())
                && frac.bytes().all(|b| b.is_ascii_digit())
        }
        None => !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()),
    };
    valid.then(|| Decimal::from_str(s).ok()).flatten()
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(Decimal),
    Ident(String),
    Str(String),
    Op(&'static str),
    Eof,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl BinOp {
    /// The operator as written in source.
    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Rem => "%",
            BinOp::Pow => "^",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "&&",
            BinOp::Or => "||",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ast {
    Num(Decimal),
    Bool(bool),
    Str(String),
    Ident(String),
    Member(Box<Ast>, String),
    Index(Box<Ast>, Box<Ast>),
    Call(Box<Ast>, Vec<Ast>),
    Unary(UnOp, Box<Ast>),
    Binary(BinOp, Box<Ast>, Box<Ast>),
    Cond(Box<Ast>, Box<Ast>, Box<Ast>),
}

const OPS: [&str; 23] = [
    "==", "!=", "<=", ">=", "&&", "||", "+", "-", "*", "/", "%", "^", "(", ")", "[", "]", ".", ",",
    "<", ">", "!", "?", ":",
];

fn syntax(at: usize, msg: impl std::fmt::Display) -> Error {
    Error(format!("syntax error at {at}: {msg}"))
}

fn lex(src: &str) -> Result<Vec<(usize, Tok)>, Error> {
    if src.len() > MAX_LEN {
        return Err(Error(format!("expression longer than {MAX_LEN} bytes")));
    }
    let b = src.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() {
            let s = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
                i += 1;
            }
            // '.' followed by a digit is a decimal point; otherwise it is member access
            if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
                i += 1;
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
                    i += 1;
                }
            }
            let txt: String = src[s..i].chars().filter(|c| *c != '_').collect();
            let n = Decimal::from_str(&txt)
                .map_err(|e| syntax(s, format!("bad number '{txt}': {e}")))?;
            out.push((s, Tok::Num(n)));
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push((s, Tok::Ident(src[s..i].to_string())));
        } else if c == b'"' || c == b'\'' {
            let s = i;
            i += 1;
            while i < b.len() && b[i] != c {
                i += 1;
            }
            if i >= b.len() {
                return Err(syntax(s, "unterminated string"));
            }
            out.push((s, Tok::Str(src[s + 1..i].to_string())));
            i += 1;
        } else {
            let op = OPS
                .iter()
                .find(|op| src[i..].starts_with(**op))
                .ok_or_else(|| {
                    syntax(
                        i,
                        format!(
                            "unexpected character '{}'",
                            src[i..].chars().next().unwrap()
                        ),
                    )
                })?;
            out.push((i, Tok::Op(op)));
            i += op.len();
        }
    }
    out.push((src.len(), Tok::Eof));
    Ok(out)
}

fn infix(op: &str) -> Option<(u8, u8, BinOp)> {
    // (left binding power, right binding power); right-associative when rbp < lbp
    Some(match op {
        "||" => (2, 3, BinOp::Or),
        "&&" => (4, 5, BinOp::And),
        "==" => (6, 7, BinOp::Eq),
        "!=" => (6, 7, BinOp::Ne),
        "<" => (8, 9, BinOp::Lt),
        "<=" => (8, 9, BinOp::Le),
        ">" => (8, 9, BinOp::Gt),
        ">=" => (8, 9, BinOp::Ge),
        "+" => (10, 11, BinOp::Add),
        "-" => (10, 11, BinOp::Sub),
        "*" => (12, 13, BinOp::Mul),
        "/" => (12, 13, BinOp::Div),
        "%" => (12, 13, BinOp::Rem),
        "^" => (17, 16, BinOp::Pow),
        _ => return None,
    })
}
const PREFIX_BP: u8 = 14; // unary minus/not: tighter than * but looser than ^

struct Parser {
    toks: Vec<(usize, Tok)>,
    pos: usize,
    depth: usize,
}

/// Parse, returning the AST. Rejects trees deeper than [`MAX_HEIGHT`].
pub fn parse(src: &str) -> Result<Ast, Error> {
    let mut p = Parser {
        toks: lex(src)?,
        pos: 0,
        depth: 0,
    };
    let (ast, _) = p.expr(0)?;
    match p.peek() {
        Tok::Eof => Ok(ast),
        t => Err(syntax(p.at(), format!("unexpected {}", describe(t)))),
    }
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Num(n) => format!("number {n}"),
        Tok::Ident(s) => format!("'{s}'"),
        Tok::Str(s) => format!("string \"{s}\""),
        Tok::Op(o) => format!("'{o}'"),
        Tok::Eof => "end of expression".into(),
    }
}

type Parsed = Result<(Ast, usize), Error>;

fn check_height(h: usize, at: usize) -> Result<usize, Error> {
    if h > MAX_HEIGHT {
        Err(syntax(at, "expression too complex"))
    } else {
        Ok(h)
    }
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].1
    }
    fn at(&self) -> usize {
        self.toks[self.pos].0
    }
    fn bump(&mut self) -> (usize, Tok) {
        let t = self.toks[self.pos].clone();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        t
    }
    fn expect(&mut self, op: &str) -> Result<(), Error> {
        let (at, t) = self.bump();
        match t {
            Tok::Op(o) if o == op => Ok(()),
            t => Err(syntax(
                at,
                format!("expected '{op}' but found {}", describe(&t)),
            )),
        }
    }

    fn expr(&mut self, min_bp: u8) -> Parsed {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(syntax(self.at(), "expression nested too deeply"));
        }
        let (mut lhs, mut h) = self.prefix()?;
        loop {
            let at = self.at();
            let op = match self.peek() {
                Tok::Op(o) => *o,
                _ => break,
            };
            if op == "?" {
                if min_bp > 1 {
                    break;
                }
                self.bump();
                let (then, h1) = self.expr(0)?;
                self.expect(":")?;
                let (els, h2) = self.expr(1)?;
                h = check_height(1 + h.max(h1).max(h2), at)?;
                lhs = Ast::Cond(Box::new(lhs), Box::new(then), Box::new(els));
                continue;
            }
            let Some((lbp, rbp, bop)) = infix(op) else {
                break;
            };
            if lbp < min_bp {
                break;
            }
            self.bump();
            let (rhs, h2) = self.expr(rbp)?;
            h = check_height(1 + h.max(h2), at)?;
            lhs = Ast::Binary(bop, Box::new(lhs), Box::new(rhs));
        }
        self.depth -= 1;
        Ok((lhs, h))
    }

    fn prefix(&mut self) -> Parsed {
        let (at, t) = self.bump();
        let base = match t {
            Tok::Num(n) => Ast::Num(n),
            Tok::Str(s) => Ast::Str(s),
            Tok::Ident(s) if s == "true" => Ast::Bool(true),
            Tok::Ident(s) if s == "false" => Ast::Bool(false),
            Tok::Ident(s) => Ast::Ident(s),
            Tok::Op("(") => {
                let (e, h) = self.expr(0)?;
                self.expect(")")?;
                return self.postfix(e, h);
            }
            Tok::Op("-") => {
                let (e, h) = self.expr(PREFIX_BP)?;
                return Ok((Ast::Unary(UnOp::Neg, Box::new(e)), check_height(h + 1, at)?));
            }
            Tok::Op("!") => {
                let (e, h) = self.expr(PREFIX_BP)?;
                return Ok((Ast::Unary(UnOp::Not, Box::new(e)), check_height(h + 1, at)?));
            }
            t => return Err(syntax(at, format!("unexpected {}", describe(&t)))),
        };
        self.postfix(base, 1)
    }

    fn postfix(&mut self, mut e: Ast, mut h: usize) -> Parsed {
        loop {
            let at = self.at();
            match self.peek() {
                Tok::Op(".") => {
                    self.bump();
                    match self.bump() {
                        (_, Tok::Ident(name)) => e = Ast::Member(Box::new(e), name),
                        (at, t) => {
                            return Err(syntax(
                                at,
                                format!("expected property name, found {}", describe(&t)),
                            ));
                        }
                    }
                    h += 1;
                }
                Tok::Op("[") => {
                    self.bump();
                    let (k, hk) = self.expr(0)?;
                    self.expect("]")?;
                    e = Ast::Index(Box::new(e), Box::new(k));
                    h = 1 + h.max(hk);
                }
                Tok::Op("(") => {
                    self.bump();
                    let mut args = Vec::new();
                    let mut ha = 0;
                    if !matches!(self.peek(), Tok::Op(")")) {
                        loop {
                            let (a, h1) = self.expr(0)?;
                            ha = ha.max(h1);
                            args.push(a);
                            if matches!(self.peek(), Tok::Op(",")) {
                                self.bump();
                            } else {
                                break;
                            }
                        }
                    }
                    self.expect(")")?;
                    e = Ast::Call(Box::new(e), args);
                    h = 1 + h.max(ha);
                }
                _ => return Ok((e, h)),
            }
            check_height(h, at)?;
        }
    }
}
