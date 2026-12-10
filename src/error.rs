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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expected {
    Expression,
    Then,
    Else,
    CloseParen,
    CommaOrCloseParen,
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
