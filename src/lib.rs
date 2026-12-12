//! A small expression language and an evaluator for ordered lists of named values.
//!
//! An expression is a pure function over numbers, text, bools and tuples of one of them: no state, no effects, no loops,
//! no recursion, and the same result natively and in wasm. See `docs/language.md`.
//!
//! An expression goes through three stages:
//!
//! 1. [`parse`] gives an [`Ast`], from which [`reads`] finds the names it depends on.
//! 2. [`compile`] checks its types against an [`Env`] and gives a [`Program`].
//! 3. A [`Run`] steps the program within a budget and may be paused between steps; [`evaluate`]
//!    runs it to the end.
//!
//! A host with a list of items, some of which define names and read others, describes each as a
//! [`Node`]. A [`Plan`] works out what each depends on and whether the order allows it, and a
//! [`Store`] evaluates the list through the host's callback and keeps the results. See
//! `docs/evaluation.md`.

mod builtin;
mod compile;
mod error;
mod evaluate;
mod lex;
mod parse;
mod plan;
mod run;
mod scalar;
mod value;

pub use builtin::{Arity, Builtin, CONSTANTS};
pub use compile::{Angles, Env, Param, Program, Types, check, compile};
pub use error::{Error, ErrorKind, Expected};
pub use evaluate::{
    Bound, Ctx, Done, Evaluation, Finished, Host, Inputs, Mode, Problem, Results, Scope, Store,
};
pub use parse::{Ast, MAX_DEPTH, Reads, names_read, parse, reads, rename, rename_member};
pub use plan::{DuplicateKey, Node, OrderProblem, Plan, Planned, legal_range};
pub use run::{Random, Run, STEP_LIMIT, Status, TEXT_LIMIT, evaluate, evaluate_with};
pub use scalar::ScalarOp;
pub use value::{
    Element, KEYWORDS, Member, TUPLE_LENGTHS, Type, Value, chain_text, is_reserved, is_valid_name,
    written_name,
};

/// Whether `name` is a library function or constant.
pub fn is_library(name: &str) -> bool {
    plan::is_library(name)
}

#[cfg(test)]
mod evaluate_tests;
#[cfg(test)]
mod tests;

#[doc = include_str!("../README.md")]
#[cfg(doctest)]
pub struct ReadmeDoctests;
