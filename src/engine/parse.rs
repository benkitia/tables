//! Formula text to tokens to an expression tree. Tokens keep their byte spans, so references can
//! be highlighted while editing and rewritten in place when cells move.

use std::ops::Range;

use super::refs::{Axis, Corner, MAX_ROWS, Rect, Reference, Splice, col_index};
use super::value::ErrorKind;

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Num(f64),
    Str(String),
    Name(String),
    Ref(Reference),
    Err(ErrorKind),
    Op(Op),
    Percent,
    Open,
    Close,
    Comma,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Concat,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub span: Range<usize>,
}

#[derive(Clone, Debug)]
pub enum Expr {
    Num(f64),
    Str(String),
    Bool(bool),
    Err(ErrorKind),
    Ref(Reference),
    /// A left-out argument, as in `IF(A1,,2)`.
    Missing,
    Neg(Box<Expr>),
    Plus(Box<Expr>),
    Percent(Box<Expr>),
    Binary(Op, Box<Expr>, Box<Expr>),
    /// Each call has a slot for its choice of result during evaluation.
    Call(Box<str>, Box<[Expr]>, usize),
}

impl Expr {
    pub fn collect_reads(&self, reads: &mut Vec<Rect>) {
        match self {
            Expr::Ref(r) => reads.push(r.rect()),
            Expr::Neg(a) | Expr::Plus(a) | Expr::Percent(a) => a.collect_reads(reads),
            Expr::Binary(_, a, b) => {
                a.collect_reads(reads);
                b.collect_reads(reads);
            }
            Expr::Call(name, args, _) => {
                if matches!(name.as_ref(), "SUMIF" | "AVERAGEIF")
                    && let [Expr::Ref(r), test, Expr::Ref(target)] = args.as_ref()
                {
                    reads.push(r.rect());
                    test.collect_reads(reads);
                    reads.push(target.rect().sized_like(r.rect()));
                } else {
                    args.iter().for_each(|a| a.collect_reads(reads));
                }
            }
            _ => {}
        }
    }
}

/// Tokenizes as much of `src` as is well formed. The flag is false when it stopped early, as it
/// does on text still being typed.
pub fn tokenize(src: &str) -> (Vec<Token>, bool) {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        let tok = match b[i] {
            c if c.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b'"' => {
                let mut text = String::new();
                i += 1;
                loop {
                    let Some(end) = src[i..].find('"') else {
                        return (out, false);
                    };
                    text.push_str(&src[i..i + end]);
                    i += end + 1;
                    if b.get(i) == Some(&b'"') {
                        text.push('"');
                        i += 1;
                    } else {
                        break;
                    }
                }
                Tok::Str(text)
            }
            b'#' => {
                let Some(kind) = ErrorKind::ALL
                    .into_iter()
                    .find(|k| src[i..].starts_with(k.text()))
                else {
                    return (out, false);
                };
                i += kind.text().len();
                Tok::Err(kind)
            }
            c if c.is_ascii_alphanumeric() || matches!(c, b'$' | b'.' | b'_') => {
                if let Some((reference, len)) = scan_ref(&src[i..]) {
                    i += len;
                    Tok::Ref(reference)
                } else if c.is_ascii_digit() || c == b'.' {
                    let len = scan_number(&b[i..]);
                    let Ok(n) = src[i..i + len].parse() else {
                        return (out, false);
                    };
                    i += len;
                    Tok::Num(n)
                } else if c == b'$' {
                    return (out, false);
                } else {
                    while i < b.len()
                        && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'.' | b'_'))
                    {
                        i += 1;
                    }
                    Tok::Name(src[start..i].to_ascii_uppercase())
                }
            }
            c => {
                i += 1;
                match (c, b.get(i)) {
                    (b'<', Some(b'>')) => {
                        i += 1;
                        Tok::Op(Op::Ne)
                    }
                    (b'<', Some(b'=')) => {
                        i += 1;
                        Tok::Op(Op::Le)
                    }
                    (b'>', Some(b'=')) => {
                        i += 1;
                        Tok::Op(Op::Ge)
                    }
                    (b'<', _) => Tok::Op(Op::Lt),
                    (b'>', _) => Tok::Op(Op::Gt),
                    (b'=', _) => Tok::Op(Op::Eq),
                    (b'+', _) => Tok::Op(Op::Add),
                    (b'-', _) => Tok::Op(Op::Sub),
                    (b'*', _) => Tok::Op(Op::Mul),
                    (b'/', _) => Tok::Op(Op::Div),
                    (b'^', _) => Tok::Op(Op::Pow),
                    (b'&', _) => Tok::Op(Op::Concat),
                    (b'%', _) => Tok::Percent,
                    (b'(', _) => Tok::Open,
                    (b')', _) => Tok::Close,
                    (b',' | b';', _) => Tok::Comma,
                    _ => return (out, false),
                }
            }
        };
        out.push(Token {
            tok,
            span: start..i,
        });
    }
    (out, true)
}

fn scan_number(b: &[u8]) -> usize {
    let digits = |mut i: usize| {
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        i
    };
    let mut i = digits(0);
    if b.get(i) == Some(&b'.') {
        i = digits(i + 1);
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(b.get(i + 1), Some(b'+' | b'-')));
        let end = digits(i + 1 + sign);
        if end > i + 1 + sign {
            i = end;
        }
    }
    i
}

/// A reference at the start of `s` and its length. `LOG10(` and `A1B` are names, not references.
fn scan_ref(s: &str) -> Option<(Reference, usize)> {
    let b = s.as_bytes();
    let (start, mut len) = scan_corner(s)?;
    let mut end = None;
    if b.get(len) == Some(&b':')
        && let Some((corner, n)) = scan_corner(&s[len + 1..])
        && corner.col.is_some() == start.col.is_some()
        && corner.row.is_some() == start.row.is_some()
    {
        end = Some(corner);
        len += 1 + n;
    }
    if end.is_none() && (start.col.is_none() || start.row.is_none()) {
        return None;
    }
    match b.get(len) {
        Some(c) if c.is_ascii_alphanumeric() || matches!(c, b'_' | b'(' | b'.' | b'$') => None,
        _ => Some((Reference { start, end }, len)),
    }
}

fn scan_corner(s: &str) -> Option<(Corner, usize)> {
    let b = s.as_bytes();
    let run = |from: usize, f: fn(&u8) -> bool| b[from..].iter().take_while(|c| f(c)).count();
    let mut i = 0;
    let mut dollar = b.first() == Some(&b'$');
    i += usize::from(dollar);
    let letters = run(i, u8::is_ascii_alphabetic);
    let col = if letters > 0 {
        let at = col_index(&s[i..i + letters])?;
        i += letters;
        let abs = dollar;
        dollar = b.get(i) == Some(&b'$');
        i += usize::from(dollar);
        Some(Axis { at, abs })
    } else {
        None
    };
    let digits = run(i, u8::is_ascii_digit);
    let row = if digits > 0 {
        let n: u32 = s[i..i + digits].parse().ok()?;
        if n == 0 || n > MAX_ROWS {
            return None;
        }
        i += digits;
        Some(Axis {
            at: n - 1,
            abs: dollar,
        })
    } else if dollar {
        return None;
    } else {
        None
    };
    (col.is_some() || row.is_some()).then_some((Corner { col, row }, i))
}

/// Parses the text after `=`.
pub fn parse(src: &str) -> Result<Expr, ErrorKind> {
    let (toks, complete) = tokenize(src);
    if !complete {
        return Err(ErrorKind::Parse);
    }
    let mut p = Parser {
        toks: &toks,
        i: 0,
        depth: 0,
        calls: 0,
    };
    let (e, _) = p.binary(0)?;
    if p.i == toks.len() {
        Ok(e)
    } else {
        Err(ErrorKind::Parse)
    }
}

struct Parser<'a> {
    toks: &'a [Token],
    i: usize,
    depth: u32,
    calls: usize,
}

/// Bounds the parser's recursion through parentheses and prefix operators.
const MAX_DEPTH: u32 = 64;

/// The evaluator also recurses through chains the parser built in a loop. Limit
/// the height of the whole expression, even when the chains are nested.
fn deeper(height: u32) -> Result<u32, ErrorKind> {
    (height < 256).then_some(height + 1).ok_or(ErrorKind::Parse)
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i).map(|t| &t.tok)
    }

    fn eat(&mut self, tok: &Tok) -> bool {
        let hit = self.peek() == Some(tok);
        self.i += usize::from(hit);
        hit
    }

    fn binary(&mut self, min: u8) -> Result<(Expr, u32), ErrorKind> {
        let (mut lhs, mut height) = self.unary()?;
        while let Some(&Tok::Op(op)) = self.peek() {
            let prec = match op {
                Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge => 1,
                Op::Concat => 2,
                Op::Add | Op::Sub => 3,
                Op::Mul | Op::Div => 4,
                Op::Pow => 5,
            };
            if prec <= min {
                break;
            }
            self.i += 1;
            let (rhs, right) = self.binary(prec)?;
            height = deeper(height.max(right))?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok((lhs, height))
    }

    fn unary(&mut self) -> Result<(Expr, u32), ErrorKind> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(ErrorKind::Parse);
        }
        let e = if self.eat(&Tok::Op(Op::Sub)) {
            let (e, h) = self.unary()?;
            (Expr::Neg(Box::new(e)), deeper(h)?)
        } else if self.eat(&Tok::Op(Op::Add)) {
            let (e, h) = self.unary()?;
            (Expr::Plus(Box::new(e)), deeper(h)?)
        } else {
            let (mut e, mut h) = self.primary()?;
            while self.eat(&Tok::Percent) {
                h = deeper(h)?;
                e = Expr::Percent(Box::new(e));
            }
            (e, h)
        };
        self.depth -= 1;
        Ok(e)
    }

    fn primary(&mut self) -> Result<(Expr, u32), ErrorKind> {
        let tok = self.peek().cloned().ok_or(ErrorKind::Parse)?;
        self.i += 1;
        match tok {
            Tok::Num(n) if n.is_finite() => Ok((Expr::Num(n), 0)),
            Tok::Num(_) => Ok((Expr::Err(ErrorKind::Num), 0)),
            Tok::Str(s) => Ok((Expr::Str(s), 0)),
            Tok::Err(e) => Ok((Expr::Err(e), 0)),
            Tok::Ref(r) => Ok((Expr::Ref(r), 0)),
            Tok::Open => {
                let e = self.binary(0)?;
                if self.eat(&Tok::Close) {
                    Ok(e)
                } else {
                    Err(ErrorKind::Parse)
                }
            }
            Tok::Name(name) if self.eat(&Tok::Open) => {
                let slot = self.calls;
                self.calls += 1;
                let call = |args: Vec<Expr>| Expr::Call(name.into(), args.into(), slot);
                let mut args = Vec::new();
                let mut height = 0;
                if self.eat(&Tok::Close) {
                    return Ok((call(args), deeper(height)?));
                }
                loop {
                    let (arg, h) = match self.peek() {
                        Some(Tok::Comma | Tok::Close) => (Expr::Missing, 0),
                        _ => self.binary(0)?,
                    };
                    height = height.max(h);
                    args.push(arg);
                    if self.eat(&Tok::Close) {
                        return Ok((call(args), deeper(height)?));
                    }
                    if !self.eat(&Tok::Comma) {
                        return Err(ErrorKind::Parse);
                    }
                }
            }
            Tok::Name(name) => match name.as_str() {
                "TRUE" => Ok((Expr::Bool(true), 0)),
                "FALSE" => Ok((Expr::Bool(false), 0)),
                _ => Ok((Expr::Err(ErrorKind::Name), 0)),
            },
            _ => Err(ErrorKind::Parse),
        }
    }
}

/// Every reference in a formula with its byte span in `input` (which starts with `=`).
pub fn references(input: &str) -> Vec<(Reference, Range<usize>)> {
    let Some(body) = input.strip_prefix('=') else {
        return Vec::new();
    };
    tokenize(body)
        .0
        .into_iter()
        .filter_map(|t| match t.tok {
            Tok::Ref(r) => Some((r, t.span.start + 1..t.span.end + 1)),
            _ => None,
        })
        .collect()
}

fn rewrite(input: &str, f: impl Fn(&Reference) -> Option<Reference>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last = 0;
    for (r, span) in references(input) {
        out.push_str(&input[last..span.start]);
        match f(&r) {
            Some(r) => out.push_str(&r.to_string()),
            None => out.push_str(ErrorKind::Ref.text()),
        }
        last = span.end;
    }
    out.push_str(&input[last..]);
    out
}

/// The input as it reads copied `dcol` columns right and `drow` rows down.
pub fn shift_input(input: &str, dcol: i64, drow: i64) -> String {
    rewrite(input, |r| r.shifted(dcol, drow))
}

/// The input after rows or columns are inserted or deleted.
pub fn splice_input(input: &str, edit: Splice) -> String {
    rewrite(input, |r| r.spliced(edit))
}
