//! Errors from parsing, checking and running. They carry no text: a host turns a kind into its own
//! words, and the span into an underline.

use std::ops::Range;

use crate::builtin::Arity;
use crate::value::Type;

#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub kind: ErrorKind,
    /// Byte range in the source. None for an error found while running.
    pub span: Option<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ErrorKind {
    UnexpectedChar(char),
    UnterminatedText,
    /// A backtick-quoted name with no closing backtick on its line.
    UnterminatedName,
    /// ``` `` ```.
    EmptyName,
    BadEscape(char),
    /// Such as `1__0`, or too large for an f64.
    BadNumber,
    Expected(Expected),
    ChainedComparison,
    /// Nested past [`crate::MAX_DEPTH`].
    TooDeep,

    UnknownName(String),
    UnknownFunction(String),
    /// A function named without a call.
    NotCalled(String),
    /// A value, input or argument called as a function.
    NotAFunction(String),
    ArgCount {
        expected: Arity,
        found: usize,
    },
    WrongType {
        expected: Type,
        found: Type,
    },
    /// Two sides that must have the same type: `==`, `!=`, `+`, or the branches of an `if`.
    Mismatch {
        left: Type,
        right: Type,
    },
    /// A tuple of this many components, outside [`crate::TUPLE_LENGTHS`].
    TupleLength(usize),
    /// A tuple as a component of a tuple.
    NestedTuple,
    /// A host's value or argument holding a tuple that [`crate::Value::tuple`] would refuse, or a
    /// host's type naming one.
    BadTuple,
    /// A component read from a value that is no tuple.
    NotATuple(Type),
    /// A component read with letters other than `x`, `y`, `z` and `w`, more than four of them, or
    /// past the end of a tuple this long.
    NoComponent {
        name: String,
        len: u8,
    },
    /// A member an object does not have. `member` is the chain as written, such as `hall[1].min`.
    /// Boxed so the pair takes no more room than one `String`: every parser frame carries a
    /// `Result` holding an `ErrorKind`, and a larger one overflowed the stack on deep nesting.
    NoMember {
        object: Box<str>,
        member: Box<str>,
    },
    /// `[n]` on a value, which has no members.
    NotAnObject(Type),
    /// An object read as a value, called, or given an operator, rather than read for a member.
    ObjectAsValue(String),
    BadParamName(String),
    DuplicateParam(String),
    /// More than a `u16` of literals or called functions, or a `u8` of arguments.
    TooLarge,

    /// The run was given fewer input values than the program reads.
    MissingInputs {
        needed: u16,
        found: usize,
    },
    /// The result is NaN or infinite.
    NotFinite,
    /// The run took more than [`crate::STEP_LIMIT`] steps.
    TooManySteps,
    /// Joined text grew past [`crate::TEXT_LIMIT`] bytes.
    TextTooLong,
    /// A random function ran with no [`crate::Random`] to draw from.
    NoRandom,
    /// The host's [`crate::Random`] gave a number outside [0, 1).
    BadRandom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expected {
    Expression,
    Then,
    Else,
    CloseParen,
    CommaOrCloseParen,
    /// A component's letters or a member's name, after a `.`.
    Component,
    /// A whole number, after a `[`.
    Index,
    CloseBracket,
    End,
}

impl Error {
    pub(crate) fn at(kind: ErrorKind, span: Range<usize>) -> Error {
        Error {
            kind,
            span: Some(span),
        }
    }

    pub(crate) fn run(kind: ErrorKind) -> Error {
        Error { kind, span: None }
    }
}
