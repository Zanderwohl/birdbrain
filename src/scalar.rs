//! A program as ops on numbers alone, for a host that runs it somewhere [`crate::Run`] cannot, such
//! as a shader.

use crate::builtin::Builtin;
use crate::compile::{Op, Program};
use crate::value::Value;

/// One op of a stack machine over numbers, in the order [`crate::Run`] takes them. A Bool is 1 or 0.
/// A binary op pops its right operand first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScalarOp {
    Push(f64),
    /// A slot of the run's inputs.
    Input(u16),
    Neg,
    Not,
    Add,
    Sub,
    Mul,
    Div,
    /// Takes the sign of its left operand.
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
    /// Pops the else value, the then value and the condition, and pushes the one chosen.
    Select,
    /// Pops this many arguments, the last first. [`Builtin::SinDegrees`] and its like stand in for
    /// the radian functions when the host's angles are degrees.
    Call(Builtin, u8),
}

impl Program {
    /// `None` when it uses text, a tuple, a random function, a function Variable or an argument.
    /// The host's arithmetic decides how closely its results match a [`crate::Run`]'s.
    pub fn scalar_ops(&self) -> Option<Vec<ScalarOp>> {
        if self.draws || !self.functions.is_empty() || !self.params.is_empty() {
            return None;
        }
        self.ops
            .iter()
            .map(|&op| {
                Some(match op {
                    Op::Push(i) => ScalarOp::Push(match self.literals[i as usize] {
                        Value::Number(n) => n,
                        Value::Bool(b) => f64::from(b),
                        Value::Text(_) | Value::Tuple(_) => return None,
                    }),
                    Op::Input(slot) => ScalarOp::Input(slot),
                    Op::Neg => ScalarOp::Neg,
                    Op::Not => ScalarOp::Not,
                    Op::Add => ScalarOp::Add,
                    Op::Sub => ScalarOp::Sub,
                    Op::Mul => ScalarOp::Mul,
                    Op::Div => ScalarOp::Div,
                    Op::Rem => ScalarOp::Rem,
                    Op::Pow => ScalarOp::Pow,
                    Op::Eq => ScalarOp::Eq,
                    Op::Ne => ScalarOp::Ne,
                    Op::Lt => ScalarOp::Lt,
                    Op::Le => ScalarOp::Le,
                    Op::Gt => ScalarOp::Gt,
                    Op::Ge => ScalarOp::Ge,
                    Op::And => ScalarOp::And,
                    Op::Or => ScalarOp::Or,
                    Op::Select => ScalarOp::Select,
                    Op::Call(Builtin::Text, _) => return None,
                    Op::Call(b, n) => ScalarOp::Call(b, n),
                    Op::Arg(_) | Op::Tuple(_) | Op::Swizzle(_) | Op::Concat | Op::CallFn(_) => {
                        return None;
                    }
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::{Env, compile};
    use crate::parse::parse;
    use std::sync::Arc;

    struct Height;

    impl Env for Height {
        fn input(&self, name: &str) -> Option<u16> {
            (name == "y").then_some(0)
        }
        fn value(&self, _: &str) -> Option<&Value> {
            None
        }
        fn function(&self, _: &str) -> Option<&Arc<Program>> {
            None
        }
    }

    fn ops(source: &str) -> Option<Vec<ScalarOp>> {
        compile(&parse(source).unwrap(), &[], &Height)
            .unwrap()
            .scalar_ops()
    }

    #[test]
    fn numbers_and_bools_lower_in_run_order() {
        assert_eq!(
            ops("if y > 2 or false then sin(y) else -1"),
            Some(vec![
                ScalarOp::Input(0),
                ScalarOp::Push(2.0),
                ScalarOp::Gt,
                ScalarOp::Push(0.0),
                ScalarOp::Or,
                ScalarOp::Input(0),
                ScalarOp::Call(Builtin::Sin, 1),
                ScalarOp::Push(1.0),
                ScalarOp::Neg,
                ScalarOp::Select,
            ])
        );
    }

    #[test]
    fn anything_else_is_refused() {
        for source in [
            "length((y, 1))",
            "(y, 1).x",
            "if text(y) == \"1\" then 1 else 2",
            "random(y)",
            "if (1, 2) == (1, 2) then 1 else 0",
        ] {
            assert_eq!(ops(source), None, "{source}");
        }
    }
}
