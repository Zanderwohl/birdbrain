//! What an expression computes, and the names it may use.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Value {
    Number(f64),
    Text(String),
    Bool(bool),
    /// [`TUPLE_LENGTHS`] long, every component a scalar of one type. Built through
    /// [`Value::tuple`], which holds to that.
    Tuple(Vec<Value>),
}

/// How long a tuple may be.
pub const TUPLE_LENGTHS: std::ops::RangeInclusive<usize> = 2..=4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Type {
    Number,
    Text,
    Bool,
    /// The type of every component, and how many there are.
    Tuple(Element, u8),
}

/// What a tuple may hold: a scalar type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Element {
    Number,
    Text,
    Bool,
}

impl Element {
    pub fn ty(self) -> Type {
        match self {
            Element::Number => Type::Number,
            Element::Text => Type::Text,
            Element::Bool => Type::Bool,
        }
    }

    /// None for a tuple, which no tuple may hold.
    pub fn of(ty: Type) -> Option<Element> {
        match ty {
            Type::Number => Some(Element::Number),
            Type::Text => Some(Element::Text),
            Type::Bool => Some(Element::Bool),
            Type::Tuple(..) => None,
        }
    }
}

impl Type {
    /// The scalar types.
    pub const ALL: [Type; 3] = [Type::Number, Type::Text, Type::Bool];

    /// A tuple's element type and length.
    pub fn tuple(self) -> Option<(Element, u8)> {
        match self {
            Type::Tuple(element, len) => Some((element, len)),
            _ => None,
        }
    }

    /// A number, or a tuple of numbers: what arithmetic takes.
    pub fn is_numeric(self) -> bool {
        matches!(self, Type::Number | Type::Tuple(Element::Number, _))
    }
}

impl Value {
    /// Panics on a tuple that [`Value::tuple`] would refuse; [`Value::is_well_formed`] says.
    pub fn ty(&self) -> Type {
        match self {
            Value::Number(_) => Type::Number,
            Value::Text(_) => Type::Text,
            Value::Bool(_) => Type::Bool,
            Value::Tuple(components) => {
                let element = Element::of(components[0].ty()).expect("a tuple holds scalars");
                Type::Tuple(element, components.len() as u8)
            }
        }
    }

    /// None unless `components` are [`TUPLE_LENGTHS`] long and all scalars of one type.
    pub fn tuple(components: Vec<Value>) -> Option<Value> {
        let first = Element::of(components.first()?.ty())?;
        let fits = TUPLE_LENGTHS.contains(&components.len())
            && components
                .iter()
                .all(|c| Element::of(c.ty()) == Some(first));
        fits.then_some(Value::Tuple(components))
    }

    /// False for a tuple that [`Value::tuple`] would refuse, which a host can build directly or
    /// read from a file.
    pub fn is_well_formed(&self) -> bool {
        match self {
            Value::Tuple(components) => Value::tuple(components.clone()).is_some(),
            _ => true,
        }
    }

    /// A tuple of numbers, such as a point.
    pub fn numbers(components: &[f64]) -> Option<Value> {
        Value::tuple(components.iter().map(|&n| Value::Number(n)).collect())
    }

    /// Each component as a number, if this is a tuple of numbers.
    pub fn as_numbers(&self) -> Option<Vec<f64>> {
        match self {
            Value::Tuple(components) => components
                .iter()
                .map(|c| match c {
                    Value::Number(n) => Some(*n),
                    _ => None,
                })
                .collect(),
            _ => None,
        }
    }

    /// A stand-in of type `ty`: zero, empty text, false, or a tuple of those.
    pub fn zero(ty: Type) -> Value {
        match ty {
            Type::Number => Value::Number(0.0),
            Type::Text => Value::Text(String::new()),
            Type::Bool => Value::Bool(false),
            Type::Tuple(element, len) => {
                Value::Tuple(vec![Value::zero(element.ty()); len as usize])
            }
        }
    }

    /// Whether every number in it is finite.
    pub(crate) fn is_finite(&self) -> bool {
        match self {
            Value::Number(n) => n.is_finite(),
            Value::Tuple(components) => components.iter().all(Value::is_finite),
            _ => true,
        }
    }

    /// Keeps what the new type can hold. Lossy: undo is how to get the old value back.
    pub fn convert(&self, to: Type) -> Value {
        match (self, to) {
            (Value::Tuple(components), Type::Tuple(element, len)) => Value::Tuple(
                (0..len as usize)
                    .map(|i| match components.get(i) {
                        Some(c) => c.convert(element.ty()),
                        None => Value::zero(element.ty()),
                    })
                    .collect(),
            ),
            (Value::Tuple(components), _) => components[0].convert(to),
            (_, Type::Tuple(element, len)) => {
                Value::Tuple(vec![self.convert(element.ty()); len as usize])
            }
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
            Value::Tuple(components) => {
                write!(f, "(")?;
                for (i, c) in components.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{c}")?;
                }
                write!(f, ")")
            }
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

/// One step of a member read: `.name` or `[n]`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Member {
    Name(String),
    Index(u32),
}

/// `name` as an expression writes it: plain when it can be, else in backticks.
pub fn written_name(name: &str) -> String {
    if is_valid_name(name) {
        return name.to_string();
    }
    let escaped = name.replace('\\', "\\\\").replace('`', "\\`");
    format!("`{escaped}`")
}

/// A member chain as an expression writes it after its object's name: `.min`, `[3]`, `.hall[1].min`.
pub fn chain_text(chain: &[Member]) -> String {
    chain
        .iter()
        .map(|member| match member {
            Member::Name(name) => format!(".{}", written_name(name)),
            Member::Index(index) => format!("[{index}]"),
        })
        .collect()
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
    fn a_tuple_holds_two_to_four_scalars_of_one_type() {
        let n = Value::Number;
        assert_eq!(
            Value::tuple(vec![n(1.0), n(2.0)]).map(|t| t.ty()),
            Some(Type::Tuple(Element::Number, 2))
        );
        assert!(Value::tuple(vec![n(1.0)]).is_none());
        assert!(Value::tuple(vec![n(1.0); 5]).is_none());
        assert!(Value::tuple(vec![n(1.0), Value::Bool(true)]).is_none());
        let pair = Value::numbers(&[1.0, 2.0]).unwrap();
        assert!(Value::tuple(vec![pair.clone(), pair]).is_none());
        assert_eq!(
            Value::tuple(vec![n(1.5), Value::Number(-2.0)])
                .unwrap()
                .to_string(),
            "(1.5, -2)"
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
