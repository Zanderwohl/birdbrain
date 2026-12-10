//! Recursive descent over the grammar in `docs/language.md`, and what a parsed expression
//! reads.

use std::collections::BTreeSet;
use std::ops::Range;

use crate::compile::Param;
use crate::error::{Error, ErrorKind, Expected};
use crate::lex::{Tok, Token, lex};

/// How deep the parser may recurse and how tall the tree may grow. The checker, the compiler and
/// `Drop` recurse over the tree, and the browser's stack is small, so both are capped. A long chain
/// such as `a + b + c` grows the tree one level per operator.
pub const MAX_DEPTH: u32 = 128;

/// A parsed expression, not yet checked against what it names.
#[derive(Debug, Clone, PartialEq)]
pub struct Ast {
    pub(crate) root: Node,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Node {
    pub kind: NodeKind,
    pub span: Range<usize>,
    height: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum NodeKind {
    Number(f64),
    Text(String),
    Bool(bool),
    Name(String),
    Call {
        name: String,
        args: Vec<Node>,
    },
    Tuple(Vec<Node>),
    /// `.x`, or several letters for a tuple of those components; or a member of an object.
    Component(Box<Node>, String),
    /// `[n]`, a member of an object.
    Index(Box<Node>, u32),
    Neg(Box<Node>),
    Not(Box<Node>),
    Binary(BinOp, Box<Node>, Box<Node>),
    If(Box<Node>, Box<Node>, Box<Node>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinOp {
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

pub fn parse(src: &str) -> Result<Ast, Error> {
    let mut parser = Parser {
        tokens: lex(src)?,
        pos: 0,
        depth: 0,
        end: src.len(),
    };
    let root = parser.expr()?;
    match parser.tokens.get(parser.pos) {
        None => Ok(Ast { root }),
        Some(t) => Err(Error::at(
            ErrorKind::Expected(Expected::End),
            t.span.clone(),
        )),
    }
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: u32,
    end: usize,
}

fn node(kind: NodeKind, span: Range<usize>) -> Result<Node, Error> {
    let height = 1 + match &kind {
        NodeKind::Number(_) | NodeKind::Text(_) | NodeKind::Bool(_) | NodeKind::Name(_) => 0,
        NodeKind::Call { args, .. } | NodeKind::Tuple(args) => {
            args.iter().map(|a| a.height).max().unwrap_or(0)
        }
        NodeKind::Neg(a) | NodeKind::Not(a) | NodeKind::Component(a, _) | NodeKind::Index(a, _) => {
            a.height
        }
        NodeKind::Binary(_, a, b) => a.height.max(b.height),
        NodeKind::If(a, b, c) => a.height.max(b.height).max(c.height),
    };
    if height > MAX_DEPTH {
        return Err(Error::at(ErrorKind::TooDeep, span));
    }
    Ok(Node { kind, span, height })
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos).map(|t| &t.tok)
    }

    fn here(&self) -> Range<usize> {
        self.tokens
            .get(self.pos)
            .map_or(self.end..self.end, |t| t.span.clone())
    }

    fn bump(&mut self) -> Range<usize> {
        let span = self.here();
        self.pos += 1;
        span
    }

    fn expect(&mut self, tok: Tok, expected: Expected) -> Result<Range<usize>, Error> {
        if self.peek() == Some(&tok) {
            Ok(self.bump())
        } else {
            Err(Error::at(ErrorKind::Expected(expected), self.here()))
        }
    }

    fn nested(&mut self, f: impl FnOnce(&mut Self) -> Result<Node, Error>) -> Result<Node, Error> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Error::at(ErrorKind::TooDeep, self.here()));
        }
        let result = f(self);
        self.depth -= 1;
        result
    }

    fn expr(&mut self) -> Result<Node, Error> {
        self.nested(|p| {
            if p.peek() != Some(&Tok::If) {
                return p.disjunction();
            }
            let start = p.bump().start;
            let cond = p.expr()?;
            p.expect(Tok::Then, Expected::Then)?;
            let then = p.expr()?;
            p.expect(Tok::Else, Expected::Else)?;
            let other = p.expr()?;
            let span = start..other.span.end;
            node(
                NodeKind::If(Box::new(cond), Box::new(then), Box::new(other)),
                span,
            )
        })
    }

    fn left_chain(
        &mut self,
        next: fn(&mut Self) -> Result<Node, Error>,
        op_of: fn(&Tok) -> Option<BinOp>,
    ) -> Result<Node, Error> {
        let mut left = next(self)?;
        while let Some(op) = self.peek().and_then(op_of) {
            self.bump();
            let right = next(self)?;
            left = binary(op, left, right)?;
        }
        Ok(left)
    }

    fn disjunction(&mut self) -> Result<Node, Error> {
        self.left_chain(Self::conjunction, |t| (t == &Tok::Or).then_some(BinOp::Or))
    }

    fn conjunction(&mut self) -> Result<Node, Error> {
        self.left_chain(Self::negation, |t| (t == &Tok::And).then_some(BinOp::And))
    }

    fn negation(&mut self) -> Result<Node, Error> {
        if self.peek() != Some(&Tok::Not) {
            return self.comparison();
        }
        let start = self.bump().start;
        let inner = self.nested(Self::negation)?;
        let span = start..inner.span.end;
        node(NodeKind::Not(Box::new(inner)), span)
    }

    fn comparison(&mut self) -> Result<Node, Error> {
        let left = self.sum()?;
        let Some(op) = self.peek().and_then(compare_op) else {
            return Ok(left);
        };
        self.bump();
        let right = self.sum()?;
        if self.peek().and_then(compare_op).is_some() {
            return Err(Error::at(ErrorKind::ChainedComparison, self.here()));
        }
        binary(op, left, right)
    }

    fn sum(&mut self) -> Result<Node, Error> {
        self.left_chain(Self::product, |t| match t {
            Tok::Plus => Some(BinOp::Add),
            Tok::Minus => Some(BinOp::Sub),
            _ => None,
        })
    }

    fn product(&mut self) -> Result<Node, Error> {
        self.left_chain(Self::power, |t| match t {
            Tok::Star => Some(BinOp::Mul),
            Tok::Slash => Some(BinOp::Div),
            Tok::Percent => Some(BinOp::Rem),
            _ => None,
        })
    }

    /// `unary [ "^" power ]`: right-associative, and unary minus binds tighter, so `-2^2` is 4.
    fn power(&mut self) -> Result<Node, Error> {
        let base = self.unary()?;
        if self.peek() != Some(&Tok::Caret) {
            return Ok(base);
        }
        self.bump();
        let exponent = self.nested(Self::power)?;
        binary(BinOp::Pow, base, exponent)
    }

    fn unary(&mut self) -> Result<Node, Error> {
        if self.peek() != Some(&Tok::Minus) {
            let inner = self.primary()?;
            return self.components(inner);
        }
        let start = self.bump().start;
        let inner = self.nested(Self::unary)?;
        let span = start..inner.span.end;
        node(NodeKind::Neg(Box::new(inner)), span)
    }

    /// `primary { "." name | "[" whole number "]" }`, binding tighter than unary minus and `^`.
    /// Called after `primary` returns rather than around it, so nesting costs no extra stack frame.
    #[inline(never)]
    fn components(&mut self, mut inner: Node) -> Result<Node, Error> {
        loop {
            match self.peek() {
                Some(Tok::Dot) => {
                    self.bump();
                    let Some(Tok::Name(name)) = self.peek().cloned() else {
                        return Err(Error::at(
                            ErrorKind::Expected(Expected::Component),
                            self.here(),
                        ));
                    };
                    let end = self.bump().end;
                    let span = inner.span.start..end;
                    inner = node(NodeKind::Component(Box::new(inner), name), span)?;
                }
                Some(Tok::LBracket) => {
                    self.bump();
                    // A literal only: what an index finds must be known before anything runs.
                    let index = match self.peek() {
                        Some(&Tok::Number(n))
                            if n.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(&n) =>
                        {
                            n as u32
                        }
                        _ => {
                            return Err(Error::at(
                                ErrorKind::Expected(Expected::Index),
                                self.here(),
                            ));
                        }
                    };
                    self.bump();
                    let close = self.expect(Tok::RBracket, Expected::CloseBracket)?;
                    let span = inner.span.start..close.end;
                    inner = node(NodeKind::Index(Box::new(inner), index), span)?;
                }
                _ => return Ok(inner),
            }
        }
    }

    fn primary(&mut self) -> Result<Node, Error> {
        let span = self.here();
        let kind = match self.peek().cloned() {
            Some(Tok::Number(n)) => NodeKind::Number(n),
            Some(Tok::Text(t)) => NodeKind::Text(t),
            Some(Tok::True) => NodeKind::Bool(true),
            Some(Tok::False) => NodeKind::Bool(false),
            Some(Tok::Name(name)) => {
                self.bump();
                if self.peek() != Some(&Tok::LParen) {
                    return node(NodeKind::Name(name), span);
                }
                return self.call(name, span.start);
            }
            Some(Tok::LParen) => {
                self.bump();
                let mut inner = self.expr()?;
                if self.peek() != Some(&Tok::Comma) {
                    let close = self.expect(Tok::RParen, Expected::CloseParen)?;
                    inner.span = span.start..close.end;
                    return Ok(inner);
                }
                return self.tuple(inner, span.start);
            }
            _ => return Err(Error::at(ErrorKind::Expected(Expected::Expression), span)),
        };
        self.bump();
        node(kind, span)
    }

    /// The rest of a tuple after its first component, up to the `)`.
    #[inline(never)]
    fn tuple(&mut self, first: Node, start: usize) -> Result<Node, Error> {
        let mut items = vec![first];
        let close = loop {
            match self.peek() {
                Some(Tok::Comma) => {
                    self.bump();
                    items.push(self.expr()?);
                }
                Some(Tok::RParen) => break self.bump(),
                _ => {
                    return Err(Error::at(
                        ErrorKind::Expected(Expected::CommaOrCloseParen),
                        self.here(),
                    ));
                }
            }
        };
        node(NodeKind::Tuple(items), start..close.end)
    }

    fn call(&mut self, name: String, start: usize) -> Result<Node, Error> {
        self.bump();
        let mut args = Vec::new();
        let close = if self.peek() == Some(&Tok::RParen) {
            self.bump()
        } else {
            loop {
                args.push(self.expr()?);
                match self.peek() {
                    Some(Tok::Comma) => {
                        self.bump();
                    }
                    Some(Tok::RParen) => break self.bump(),
                    _ => {
                        return Err(Error::at(
                            ErrorKind::Expected(Expected::CommaOrCloseParen),
                            self.here(),
                        ));
                    }
                }
            }
        };
        node(NodeKind::Call { name, args }, start..close.end)
    }
}

fn compare_op(t: &Tok) -> Option<BinOp> {
    match t {
        Tok::EqEq => Some(BinOp::Eq),
        Tok::Ne => Some(BinOp::Ne),
        Tok::Lt => Some(BinOp::Lt),
        Tok::Le => Some(BinOp::Le),
        Tok::Gt => Some(BinOp::Gt),
        Tok::Ge => Some(BinOp::Ge),
        _ => None,
    }
}

fn binary(op: BinOp, left: Node, right: Node) -> Result<Node, Error> {
    let span = left.span.start..right.span.end;
    node(NodeKind::Binary(op, Box::new(left), Box::new(right)), span)
}

/// What an expression reads, found from its text alone. A name in a branch never taken still
/// counts, so this may report more than a run uses, never less.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reads {
    /// Every name read or called that is not one of `params`: a host's inputs, the Variables above,
    /// library names, and names that are none of those, which the checker reports.
    pub names: BTreeSet<String>,
}

impl Reads {
    pub fn contains(&self, name: &str) -> bool {
        self.names.contains(name)
    }
}

pub fn reads(ast: &Ast, params: &[Param]) -> Reads {
    let mut out = Reads::default();
    collect(&ast.root, params, &mut out);
    out
}

/// The names `source` reads, or none if it does not parse.
pub fn names_read(source: &str, params: &[Param]) -> BTreeSet<String> {
    parse(source)
        .map(|ast| reads(&ast, params).names)
        .unwrap_or_default()
}

/// `source` with every read of the name `old` written as `new`, quoted if it needs quotes. A name
/// after a dot is a member and a parameter is local, so neither is rewritten. `None` if `source`
/// does not lex or reads no `old`.
pub fn rename(source: &str, old: &str, new: &str, params: &[Param]) -> Option<String> {
    let tokens = lex(source).ok()?;
    let mut out = String::with_capacity(source.len());
    let mut copied = 0;
    for (at, token) in tokens.iter().enumerate() {
        let Tok::Name(name) = &token.tok else { continue };
        let member = at > 0 && tokens[at - 1].tok == Tok::Dot;
        if name != old || member || params.iter().any(|p| p.name == *name) {
            continue;
        }
        out.push_str(&source[copied..token.span.start]);
        out.push_str(&crate::value::written_name(new));
        copied = token.span.end;
    }
    (copied > 0).then(|| out + &source[copied..])
}

/// `source` with the member `old` of the object `object`, as in `object.old`, written as `new`.
/// `None` if `source` does not lex or reads no such member.
pub fn rename_member(source: &str, object: &str, old: &str, new: &str) -> Option<String> {
    let tokens = lex(source).ok()?;
    let mut out = String::with_capacity(source.len());
    let mut copied = 0;
    for window in tokens.windows(3) {
        let [root, dot, member] = window else { continue };
        let root_named = matches!(&root.tok, Tok::Name(name) if name == object);
        if !root_named || dot.tok != Tok::Dot || !matches!(&member.tok, Tok::Name(name) if name == old) {
            continue;
        }
        out.push_str(&source[copied..member.span.start]);
        out.push_str(&crate::value::written_name(new));
        copied = member.span.end;
    }
    (copied > 0).then(|| out + &source[copied..])
}

fn collect(node: &Node, params: &[Param], out: &mut Reads) {
    let mut name = |name: &str| {
        if params.iter().any(|p| p.name == name) {
            return;
        }
        out.names.insert(name.to_string());
    };
    match &node.kind {
        NodeKind::Number(_) | NodeKind::Text(_) | NodeKind::Bool(_) => {}
        NodeKind::Name(n) => name(n),
        NodeKind::Call { name: n, args } => {
            name(n);
            for a in args {
                collect(a, params, out);
            }
        }
        NodeKind::Tuple(items) => {
            for a in items {
                collect(a, params, out);
            }
        }
        NodeKind::Neg(a) | NodeKind::Not(a) | NodeKind::Component(a, _) | NodeKind::Index(a, _) => {
            collect(a, params, out)
        }
        NodeKind::Binary(_, a, b) => {
            collect(a, params, out);
            collect(b, params, out);
        }
        NodeKind::If(a, b, c) => {
            collect(a, params, out);
            collect(b, params, out);
            collect(c, params, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::Type;

    /// The tree as fully parenthesized text, so a test states the grouping it expects.
    fn shape(src: &str) -> String {
        fn show(n: &Node) -> String {
            match &n.kind {
                NodeKind::Number(x) => x.to_string(),
                NodeKind::Text(t) => format!("{t:?}"),
                NodeKind::Bool(b) => b.to_string(),
                NodeKind::Name(n) => n.clone(),
                NodeKind::Call { name, args } => {
                    let args: Vec<_> = args.iter().map(show).collect();
                    format!("{name}({})", args.join(", "))
                }
                NodeKind::Tuple(items) => {
                    let items: Vec<_> = items.iter().map(show).collect();
                    format!("<{}>", items.join(", "))
                }
                NodeKind::Component(a, name) => format!("{}.{name}", show(a)),
                NodeKind::Index(a, index) => format!("{}[{index}]", show(a)),
                NodeKind::Neg(a) => format!("(-{})", show(a)),
                NodeKind::Not(a) => format!("(not {})", show(a)),
                NodeKind::Binary(op, a, b) => format!("({} {op:?} {})", show(a), show(b)),
                NodeKind::If(a, b, c) => format!("(if {} {} {})", show(a), show(b), show(c)),
            }
        }
        show(&parse(src).unwrap().root)
    }

    fn fails(src: &str) -> Error {
        parse(src).unwrap_err()
    }

    #[test]
    fn member_chains_bind_tighter_than_minus_and_power() {
        assert_eq!(shape("-route[3].y^2"), "((-route[3].y) Pow 2)");
        assert_eq!(shape("`Main Hall`.max"), "Main Hall.max");
        assert_eq!(shape("m.hall[1].min.x"), "m.hall[1].min.x");
    }

    #[test]
    fn precedence() {
        assert_eq!(shape("-2^2"), "((-2) Pow 2)");
        assert_eq!(shape("2^-1"), "(2 Pow (-1))");
        assert_eq!(shape("2^3^2"), "(2 Pow (3 Pow 2))");
        assert_eq!(shape("1 - 2 - 3"), "((1 Sub 2) Sub 3)");
        assert_eq!(shape("1 + 2 * 3 % 4"), "(1 Add ((2 Mul 3) Rem 4))");
        assert_eq!(
            shape("a < b + 1 and not c or d"),
            "(((a Lt (b Add 1)) And (not c)) Or d)"
        );
        assert_eq!(shape("not a == b"), "(not (a Eq b))");
        assert_eq!(shape("(1 + 2) * 3"), "((1 Add 2) Mul 3)");
        assert_eq!(shape("a - -b"), "(a Sub (-b))");
    }

    #[test]
    fn conditionals_and_calls() {
        assert_eq!(
            shape("if a then 1 else if b then 2 else 3"),
            "(if a 1 (if b 2 3))"
        );
        assert_eq!(shape("1 + (if a then 2 else 3)"), "(1 Add (if a 2 3))");
        assert_eq!(shape("clamp(x, 0, max(a, b))"), "clamp(x, 0, max(a, b))");
        assert_eq!(shape("f()"), "f()");
        assert_eq!(shape(r#""a" + "b""#), r#"("a" Add "b")"#);
    }

    #[test]
    fn tuples_and_components() {
        assert_eq!(shape("(1, 2)"), "<1, 2>");
        assert_eq!(shape("(1)"), "1");
        assert_eq!(shape("(a, (b, c)).x"), "<a, <b, c>>.x");
        assert_eq!(shape("-p.x^2"), "((-p.x) Pow 2)");
        assert_eq!(shape("f(x).yz.x"), "f(x).yz.x");
        assert_eq!(shape("(1, 2, 3, 4, 5)"), "<1, 2, 3, 4, 5>");
        assert_eq!(fails("p.").kind, ErrorKind::Expected(Expected::Component));
        assert_eq!(fails("p.1").kind, ErrorKind::Expected(Expected::Component));
        assert_eq!(
            fails("(1, 2").kind,
            ErrorKind::Expected(Expected::CommaOrCloseParen)
        );
    }

    #[test]
    fn errors_point_at_the_problem() {
        let e = fails("1 + if a then 2 else 3");
        assert_eq!(
            (e.kind, e.span),
            (ErrorKind::Expected(Expected::Expression), Some(4..6))
        );
        let e = fails("a < b < c");
        assert_eq!((e.kind, e.span), (ErrorKind::ChainedComparison, Some(6..7)));
        assert_eq!(fails("").kind, ErrorKind::Expected(Expected::Expression));
        assert_eq!(fails("(1").kind, ErrorKind::Expected(Expected::CloseParen));
        assert_eq!(
            fails("f(1 2)").kind,
            ErrorKind::Expected(Expected::CommaOrCloseParen)
        );
        assert_eq!(
            fails("if a 1 else 2").kind,
            ErrorKind::Expected(Expected::Then)
        );
        assert_eq!(
            fails("if a then 1").kind,
            ErrorKind::Expected(Expected::Else)
        );
        let e = fails("1 2");
        assert_eq!(
            (e.kind, e.span),
            (ErrorKind::Expected(Expected::End), Some(2..3))
        );
        assert_eq!(parse("(1 + 2) * 3").unwrap().root.span, 0..11);
    }

    #[test]
    fn depth_is_capped() {
        let deep = format!("{}1{}", "(".repeat(500), ")".repeat(500));
        assert_eq!(fails(&deep).kind, ErrorKind::TooDeep);
        let long = vec!["1"; 500].join(" + ");
        assert_eq!(fails(&long).kind, ErrorKind::TooDeep);
        assert_eq!(fails(&"-".repeat(500)).kind, ErrorKind::TooDeep);
        assert!(parse(&vec!["1"; 100].join(" + ")).is_ok());
    }

    #[test]
    fn reads_are_found_without_evaluating() {
        let ast = parse("if false then t else clamp(rate * x / year, lo, sea_level(1))").unwrap();
        let params = [Param {
            name: "x".into(),
            ty: Type::Number,
        }];
        let r = reads(&ast, &params);
        let names: Vec<_> = r.names.iter().map(String::as_str).collect();
        assert_eq!(names, ["clamp", "lo", "rate", "sea_level", "t", "year"]);
    }
}
