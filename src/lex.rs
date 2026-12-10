use std::ops::Range;

use crate::error::{Error, ErrorKind};
use crate::value::{is_name_char, is_name_start};

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tok {
    Number(f64),
    Text(String),
    Name(String),
    If,
    Then,
    Else,
    And,
    Or,
    Not,
    True,
    False,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Dot,
    EqEq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Token {
    pub tok: Tok,
    pub span: Range<usize>,
}

pub(crate) fn lex(src: &str) -> Result<Vec<Token>, Error> {
    let bytes = src.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while let Some(c) = src[i..].chars().next() {
        let start = i;
        let next = bytes.get(i + 1).copied();
        let (tok, end) = match c {
            c if c.is_whitespace() => {
                i += c.len_utf8();
                continue;
            }
            '0'..='9' => number(src, i)?,
            '"' => text(src, i)?,
            '`' => quoted_name(src, i)?,
            c if is_name_start(c) => {
                let end = src[i..]
                    .char_indices()
                    .find(|&(_, c)| !is_name_char(c))
                    .map_or(src.len(), |(at, _)| i + at);
                (word(&src[i..end]), end)
            }
            '+' => (Tok::Plus, i + 1),
            '-' => (Tok::Minus, i + 1),
            '*' => (Tok::Star, i + 1),
            '/' => (Tok::Slash, i + 1),
            '%' => (Tok::Percent, i + 1),
            '^' => (Tok::Caret, i + 1),
            '(' => (Tok::LParen, i + 1),
            ')' => (Tok::RParen, i + 1),
            '[' => (Tok::LBracket, i + 1),
            ']' => (Tok::RBracket, i + 1),
            ',' => (Tok::Comma, i + 1),
            '.' => (Tok::Dot, i + 1),
            '=' if next == Some(b'=') => (Tok::EqEq, i + 2),
            '!' if next == Some(b'=') => (Tok::Ne, i + 2),
            '<' if next == Some(b'=') => (Tok::Le, i + 2),
            '>' if next == Some(b'=') => (Tok::Ge, i + 2),
            '<' => (Tok::Lt, i + 1),
            '>' => (Tok::Gt, i + 1),
            c => return Err(Error::at(ErrorKind::UnexpectedChar(c), i..i + c.len_utf8())),
        };
        tokens.push(Token {
            tok,
            span: start..end,
        });
        i = end;
    }
    Ok(tokens)
}

fn word(name: &str) -> Tok {
    match name {
        "if" => Tok::If,
        "then" => Tok::Then,
        "else" => Tok::Else,
        "and" => Tok::And,
        "or" => Tok::Or,
        "not" => Tok::Not,
        "true" => Tok::True,
        "false" => Tok::False,
        _ => Tok::Name(name.to_string()),
    }
}

/// A `.` or `e` not followed by a digit ends the number, so `2else` lexes as `2` and `else`.
fn number(src: &str, start: usize) -> Result<(Tok, usize), Error> {
    let bytes = src.as_bytes();
    let digit = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_digit);
    let digits = |mut at: usize| -> Result<usize, Error> {
        while digit(at) {
            at += 1;
            if bytes.get(at) == Some(&b'_') {
                if !digit(at + 1) {
                    return Err(Error::at(ErrorKind::BadNumber, start..at + 1));
                }
                at += 1;
            }
        }
        Ok(at)
    };
    let mut end = digits(start)?;
    if bytes.get(end) == Some(&b'.') && digit(end + 1) {
        end = digits(end + 1)?;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut at = end + 1;
        if matches!(bytes.get(at), Some(b'+' | b'-')) {
            at += 1;
        }
        if digit(at) {
            while digit(at) {
                at += 1;
            }
            end = at;
        }
    }
    let cleaned: String = src[start..end].chars().filter(|&c| c != '_').collect();
    match cleaned.parse::<f64>() {
        Ok(n) if n.is_finite() => Ok((Tok::Number(n), end)),
        _ => Err(Error::at(ErrorKind::BadNumber, start..end)),
    }
}

fn text(src: &str, start: usize) -> Result<(Tok, usize), Error> {
    let mut out = String::new();
    let mut chars = src[start + 1..]
        .char_indices()
        .map(|(at, c)| (start + 1 + at, c));
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return Ok((Tok::Text(out), at + 1)),
            '\\' => match chars.next() {
                Some((_, e @ ('"' | '\\'))) => out.push(e),
                Some((e_at, e)) => {
                    return Err(Error::at(ErrorKind::BadEscape(e), at..e_at + e.len_utf8()));
                }
                None => break,
            },
            c => out.push(c),
        }
    }
    Err(Error::at(ErrorKind::UnterminatedText, start..src.len()))
}

/// A name in backticks, which may hold anything but a line break: spaces, punctuation, a keyword.
fn quoted_name(src: &str, start: usize) -> Result<(Tok, usize), Error> {
    let mut out = String::new();
    let mut chars = src[start + 1..]
        .char_indices()
        .map(|(at, c)| (start + 1 + at, c));
    while let Some((at, c)) = chars.next() {
        match c {
            '`' if out.is_empty() => {
                return Err(Error::at(ErrorKind::EmptyName, start..at + 1));
            }
            '`' => return Ok((Tok::Name(out), at + 1)),
            '\\' => match chars.next() {
                Some((_, e @ ('`' | '\\'))) => out.push(e),
                Some((e_at, e)) => {
                    return Err(Error::at(ErrorKind::BadEscape(e), at..e_at + e.len_utf8()));
                }
                None => break,
            },
            '\n' | '\r' => return Err(Error::at(ErrorKind::UnterminatedName, start..at)),
            c => out.push(c),
        }
    }
    Err(Error::at(ErrorKind::UnterminatedName, start..src.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(src: &str) -> Vec<Tok> {
        lex(src).unwrap().into_iter().map(|t| t.tok).collect()
    }

    fn fails(src: &str) -> ErrorKind {
        lex(src).unwrap_err().kind
    }

    #[test]
    fn numbers() {
        assert_eq!(toks("1_000_000"), [Tok::Number(1e6)]);
        assert_eq!(
            toks("1.5e9 2E-3 0.25"),
            [Tok::Number(1.5e9), Tok::Number(2e-3), Tok::Number(0.25)]
        );
        assert_eq!(toks("2else"), [Tok::Number(2.0), Tok::Else]);
        assert_eq!(toks("3e"), [Tok::Number(3.0), Tok::Name("e".into())]);
        assert_eq!(fails("1__0"), ErrorKind::BadNumber);
        assert_eq!(fails("1_"), ErrorKind::BadNumber);
        assert_eq!(fails("1e999"), ErrorKind::BadNumber);
        assert_eq!(toks("1."), [Tok::Number(1.0), Tok::Dot]);
        assert_eq!(
            toks("p.xz"),
            [Tok::Name("p".into()), Tok::Dot, Tok::Name("xz".into())]
        );
    }

    #[test]
    fn text_and_escapes() {
        assert_eq!(
            toks(r#""a \"b\" \\ c""#),
            [Tok::Text(r#"a "b" \ c"#.into())]
        );
        assert_eq!(fails(r#""abc"#), ErrorKind::UnterminatedText);
        assert_eq!(fails(r#""a\n""#), ErrorKind::BadEscape('n'));
    }

    #[test]
    fn quoted_names() {
        assert_eq!(
            toks("`Main Hall`.max"),
            [
                Tok::Name("Main Hall".into()),
                Tok::Dot,
                Tok::Name("max".into())
            ]
        );
        assert_eq!(toks("`if`"), [Tok::Name("if".into())]);
        assert_eq!(toks(r"`a\`b\\c`"), [Tok::Name(r"a`b\c".into())]);
        assert_eq!(fails("``"), ErrorKind::EmptyName);
        assert_eq!(fails("`open"), ErrorKind::UnterminatedName);
        assert_eq!(fails("`two\nlines`"), ErrorKind::UnterminatedName);
        assert_eq!(fails(r"`a\n`"), ErrorKind::BadEscape('n'));
        assert_eq!(lex("x + `a b`").unwrap()[2].span, 4..9);
    }

    #[test]
    fn names_words_and_operators() {
        assert_eq!(
            toks("straße_2 if not"),
            [Tok::Name("straße_2".into()), Tok::If, Tok::Not]
        );
        assert_eq!(
            toks("<= < >= > == !="),
            [Tok::Le, Tok::Lt, Tok::Ge, Tok::Gt, Tok::EqEq, Tok::Ne]
        );
        assert_eq!(fails("a = b"), ErrorKind::UnexpectedChar('='));
        assert_eq!(
            toks("a[3]"),
            [
                Tok::Name("a".into()),
                Tok::LBracket,
                Tok::Number(3.0),
                Tok::RBracket
            ]
        );
        assert_eq!(lex("  x").unwrap()[0].span, 2..3);
    }
}
