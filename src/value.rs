//! What an expression computes, and the names it may use.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Value {
    Number(f64),
    Text(String),
    Bool(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Type {
    Number,
    Text,
    Bool,
}

impl Type {
    pub const ALL: [Type; 3] = [Type::Number, Type::Text, Type::Bool];
}

impl Value {
    pub fn ty(&self) -> Type {
        match self {
            Value::Number(_) => Type::Number,
            Value::Text(_) => Type::Text,
            Value::Bool(_) => Type::Bool,
        }
    }

    /// Keeps what the new type can hold. Lossy: undo is how to get the old value back.
    pub fn convert(&self, to: Type) -> Value {
        match (self, to) {
            (Value::Number(n), Type::Text) => Value::Text(n.to_string()),
            (Value::Number(n), Type::Bool) => Value::Bool(*n != 0.0),
            (Value::Text(t), Type::Number) => Value::Number(t.trim().parse().unwrap_or(0.0)),
            (Value::Text(t), Type::Bool) => Value::Bool(matches!(
                t.trim().to_lowercase().as_str(),
                "true" | "yes" | "1"
            )),
            (Value::Bool(b), Type::Number) => Value::Number(if *b { 1.0 } else { 0.0 }),
            (Value::Bool(b), Type::Text) => Value::Text(b.to_string()),
            _ => self.clone(),
        }
    }
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Number(n) => write!(f, "{n}"),
            Value::Text(t) => write!(f, "\"{}\"", t.replace('\\', "\\\\").replace('"', "\\\"")),
            Value::Bool(b) => write!(f, "{b}"),
        }
    }
}

pub const KEYWORDS: [&str; 8] = ["if", "then", "else", "and", "or", "not", "true", "false"];

/// A keyword. A host also refuses its own input names for Variables and arguments; a library
/// function's name is not reserved, so a Variable of that name takes its place, and adding a function
/// to the library never changes what an existing expression means.
pub fn is_reserved(name: &str) -> bool {
    KEYWORDS.contains(&name)
}

/// An identifier an expression can name without quoting.
pub fn is_valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(is_name_start) && chars.all(is_name_char) && !is_reserved(name)
}

pub(crate) fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

pub(crate) fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_identifiers_that_are_not_reserved() {
        for good in ["population", "_x", "rail2", "straße", "sin", "pi", "t"] {
            assert!(is_valid_name(good), "{good}");
        }
        for bad in ["", "2rail", "has space", "a-b", "if", "true"] {
            assert!(!is_valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn text_shows_as_the_literal_that_makes_it() {
        assert_eq!(
            Value::Text(r#"say "hi" \ bye"#.into()).to_string(),
            r#""say \"hi\" \\ bye""#
        );
    }

    #[test]
    fn converting_keeps_what_the_other_type_can_hold() {
        assert_eq!(
            Value::Number(12.5).convert(Type::Text),
            Value::Text("12.5".into())
        );
        assert_eq!(
            Value::Text(" 42 ".into()).convert(Type::Number),
            Value::Number(42.0)
        );
        assert_eq!(
            Value::Text("Yes".into()).convert(Type::Bool),
            Value::Bool(true)
        );
        assert_eq!(Value::Bool(true).convert(Type::Number), Value::Number(1.0));
        assert_eq!(
            Value::Text("lots".into()).convert(Type::Number),
            Value::Number(0.0)
        );
    }
}
