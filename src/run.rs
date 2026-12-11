//! A stack machine with no jumps, which may stop after any op and go on later.
//!
//! A [`Run`] owns its stack, its place in each program and the programs themselves, so it can be
//! kept across frames and stepped within a budget each one. The browser has no threads, and a run
//! there must not hold up a frame however long it is.

use std::sync::Arc;

use crate::builtin::{Arity, apply, apply_random};
use crate::compile::{Op, Program, swizzle};
use crate::error::{Error, ErrorKind};
use crate::value::Value;

/// Every expression finishes, but function Variables that each call the one above twice double
/// the work per Variable. Past this many ops a run stops with [`ErrorKind::TooManySteps`]. The
/// count is the same on every platform, so the error is too.
pub const STEP_LIMIT: u64 = 10_000_000;

/// The most bytes joined text may hold, for the same doubling reason as [`STEP_LIMIT`].
pub const TEXT_LIMIT: usize = 64 * 1024;

/// The numbers a run's random functions draw, each in [0, 1), in op order. Both branches of an
/// `if` run, so the count depends only on the program. See `docs/language.md`.
pub trait Random {
    /// `None` when there is nothing to draw from.
    fn next(&mut self) -> Option<f64>;
}

impl<F: FnMut() -> f64> Random for F {
    fn next(&mut self) -> Option<f64> {
        Some(self())
    }
}

struct NoRandom;

impl Random for NoRandom {
    fn next(&mut self) -> Option<f64> {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Done(Value),
    /// The budget ran out first.
    Paused,
}

#[derive(Debug, Clone)]
pub struct Run {
    stack: Vec<Value>,
    frames: Vec<Frame>,
    inputs: Vec<f64>,
    steps: u64,
    outcome: Option<Result<Value, Error>>,
}

#[derive(Debug, Clone)]
struct Frame {
    program: Arc<Program>,
    pc: usize,
    /// Where this frame's arguments start on the stack.
    base: usize,
}

impl Run {
    /// `inputs` are the values of the host's input slots, the first at slot 0.
    pub fn new(program: Arc<Program>, args: Vec<Value>, inputs: &[f64]) -> Result<Run, Error> {
        if inputs.len() < program.inputs as usize {
            let (needed, found) = (program.inputs, inputs.len());
            return Err(Error::run(ErrorKind::MissingInputs { needed, found }));
        }
        if args.len() != program.params.len() {
            let expected = Arity::Exactly(program.params.len() as u8);
            return Err(Error::run(ErrorKind::ArgCount {
                expected,
                found: args.len(),
            }));
        }
        if !args.iter().all(Value::is_well_formed) {
            return Err(Error::run(ErrorKind::BadTuple));
        }
        for (arg, &expected) in args.iter().zip(&program.params) {
            if arg.ty() != expected {
                return Err(Error::run(ErrorKind::WrongType {
                    expected,
                    found: arg.ty(),
                }));
            }
        }
        Ok(Run {
            stack: args,
            frames: vec![Frame {
                program,
                pc: 0,
                base: 0,
            }],
            inputs: inputs.to_vec(),
            steps: 0,
            outcome: None,
        })
    }

    /// Ops run so far.
    pub fn steps(&self) -> u64 {
        self.steps
    }

    /// Runs at most `budget` ops. Once the run has finished, gives the same outcome again. A
    /// random function fails with [`ErrorKind::NoRandom`]; see [`Run::step_with`].
    pub fn step(&mut self, budget: u64) -> Result<Status, Error> {
        self.step_with(budget, &mut NoRandom)
    }

    /// As [`Run::step`], with random functions drawing from `random`.
    pub fn step_with(&mut self, budget: u64, random: &mut dyn Random) -> Result<Status, Error> {
        for _ in 0..budget {
            if let Some(outcome) = &self.outcome {
                return outcome.clone().map(Status::Done);
            }
            self.steps += 1;
            if self.steps > STEP_LIMIT {
                self.outcome = Some(Err(Error::run(ErrorKind::TooManySteps)));
                continue;
            }
            if let Err(e) = self.op(random) {
                self.outcome = Some(Err(e));
            }
        }
        match &self.outcome {
            Some(outcome) => outcome.clone().map(Status::Done),
            None => Ok(Status::Paused),
        }
    }

    /// Runs one op, or returns from the current frame if its ops are spent.
    fn op(&mut self, random: &mut dyn Random) -> Result<(), Error> {
        let frame = self
            .frames
            .last_mut()
            .expect("a run with no frames has an outcome");
        let Some(&op) = frame.program.ops.get(frame.pc) else {
            let base = frame.base;
            let value = self
                .stack
                .pop()
                .expect("a checked program leaves one value");
            self.stack.truncate(base);
            self.frames.pop();
            if !self.frames.is_empty() {
                self.stack.push(value);
            } else if !value.is_finite() {
                return Err(Error::run(ErrorKind::NotFinite));
            } else {
                self.outcome = Some(Ok(value));
            }
            return Ok(());
        };
        frame.pc += 1;
        let stack = &mut self.stack;
        match op {
            Op::Push(i) => stack.push(frame.program.literals[i as usize].clone()),
            Op::Input(slot) => stack.push(Value::Number(self.inputs[slot as usize])),
            Op::Arg(i) => stack.push(stack[frame.base + i as usize].clone()),
            Op::Tuple(n) => {
                let from = stack.len() - n as usize;
                let components = stack.split_off(from);
                stack.push(Value::Tuple(components));
            }
            Op::Swizzle(code) => {
                let Value::Tuple(components) = pop(stack) else {
                    unreachable!("the checker reads components only of a tuple")
                };
                let mut picked: Vec<Value> = swizzle::decode(code)
                    .map(|i| components[i].clone())
                    .collect();
                stack.push(match picked.len() {
                    1 => picked.remove(0),
                    _ => Value::Tuple(picked),
                });
            }
            Op::Neg => {
                let a = pop(stack);
                stack.push(map(a, |x| -x));
            }
            Op::Not => {
                let a = boolean(stack);
                stack.push(Value::Bool(!a));
            }
            Op::Add => arithmetic(stack, |a, b| a + b),
            Op::Sub => arithmetic(stack, |a, b| a - b),
            Op::Mul => arithmetic(stack, |a, b| a * b),
            Op::Div => arithmetic(stack, |a, b| a / b),
            Op::Rem => numbers(stack, |a, b| a % b),
            Op::Pow => numbers(stack, libm::pow),
            Op::Concat => {
                let b = text(stack);
                let mut a = text(stack);
                if a.len() + b.len() > TEXT_LIMIT {
                    return Err(Error::run(ErrorKind::TextTooLong));
                }
                a.push_str(&b);
                stack.push(Value::Text(a));
            }
            Op::Eq | Op::Ne => {
                let b = pop(stack);
                let a = pop(stack);
                stack.push(Value::Bool((a == b) == (op == Op::Eq)));
            }
            Op::Lt => compare(stack, |a, b| a < b),
            Op::Le => compare(stack, |a, b| a <= b),
            Op::Gt => compare(stack, |a, b| a > b),
            Op::Ge => compare(stack, |a, b| a >= b),
            Op::And | Op::Or => {
                let b = boolean(stack);
                let a = boolean(stack);
                stack.push(Value::Bool(if op == Op::And { a && b } else { a || b }));
            }
            Op::Select => {
                let other = pop(stack);
                let then = pop(stack);
                let chosen = if boolean(stack) { then } else { other };
                stack.push(chosen);
            }
            Op::Call(b, n) if b.draws() > 0 => {
                // Every draw is taken before any is judged, so a call takes its full count.
                let mut drawn = [None; 2];
                for draw in &mut drawn[..b.draws()] {
                    *draw = random.next();
                }
                let mut draws = [0.0; 2];
                for (draw, value) in draws.iter_mut().zip(&drawn[..b.draws()]) {
                    let value = value.ok_or(Error::run(ErrorKind::NoRandom))?;
                    if !(0.0..1.0).contains(&value) {
                        return Err(Error::run(ErrorKind::BadRandom));
                    }
                    *draw = value;
                }
                let from = stack.len() - n as usize;
                let value = apply_random(b, &stack[from..], &draws);
                stack.truncate(from);
                stack.push(value);
            }
            Op::Call(b, n) => {
                let from = stack.len() - n as usize;
                let value = apply(b, &stack[from..]);
                if matches!(&value, Value::Text(t) if t.len() > TEXT_LIMIT) {
                    return Err(Error::run(ErrorKind::TextTooLong));
                }
                stack.truncate(from);
                stack.push(value);
            }
            Op::CallFn(i) => {
                let program = frame.program.functions[i as usize].clone();
                let base = stack.len() - program.params.len();
                self.frames.push(Frame {
                    program,
                    pc: 0,
                    base,
                });
            }
        }
        Ok(())
    }
}

pub fn evaluate(program: Arc<Program>, args: Vec<Value>, inputs: &[f64]) -> Result<Value, Error> {
    evaluate_with(program, args, inputs, &mut NoRandom)
}

/// As [`evaluate`], with random functions drawing from `random`.
pub fn evaluate_with(
    program: Arc<Program>,
    args: Vec<Value>,
    inputs: &[f64],
    random: &mut dyn Random,
) -> Result<Value, Error> {
    match Run::new(program, args, inputs)?.step_with(u64::MAX, random)? {
        Status::Done(value) => Ok(value),
        Status::Paused => unreachable!("a run stops at STEP_LIMIT, below u64::MAX"),
    }
}

fn pop(stack: &mut Vec<Value>) -> Value {
    stack.pop().expect("the checker balances the stack")
}

fn number(stack: &mut Vec<Value>) -> f64 {
    match pop(stack) {
        Value::Number(n) => n,
        v => unreachable!("the checker allowed {v} as a number"),
    }
}

fn boolean(stack: &mut Vec<Value>) -> bool {
    match pop(stack) {
        Value::Bool(b) => b,
        v => unreachable!("the checker allowed {v} as a bool"),
    }
}

fn text(stack: &mut Vec<Value>) -> String {
    match pop(stack) {
        Value::Text(t) => t,
        v => unreachable!("the checker allowed {v} as text"),
    }
}

fn numbers(stack: &mut Vec<Value>, f: impl Fn(f64, f64) -> f64) {
    let b = number(stack);
    let a = number(stack);
    stack.push(Value::Number(f(a, b)));
}

fn map(value: Value, f: impl Fn(f64) -> f64) -> Value {
    let number = |v: Value| match v {
        Value::Number(n) => f(n),
        v => unreachable!("the checker allowed {v} in arithmetic"),
    };
    match value {
        Value::Tuple(components) => Value::Tuple(
            components
                .into_iter()
                .map(|c| Value::Number(number(c)))
                .collect(),
        ),
        v => Value::Number(number(v)),
    }
}

/// Between two numbers, two tuples of numbers one component at a time, or a tuple and a number.
fn arithmetic(stack: &mut Vec<Value>, f: impl Fn(f64, f64) -> f64) {
    let b = pop(stack);
    let a = pop(stack);
    let result = match (a, b) {
        (Value::Number(a), Value::Number(b)) => Value::Number(f(a, b)),
        (Value::Tuple(a), Value::Tuple(b)) => Value::Tuple(
            a.into_iter()
                .zip(b)
                .map(|pair| match pair {
                    (Value::Number(a), Value::Number(b)) => Value::Number(f(a, b)),
                    _ => unreachable!("the checker allowed only numbers"),
                })
                .collect(),
        ),
        (tuple @ Value::Tuple(_), Value::Number(b)) => map(tuple, |a| f(a, b)),
        (Value::Number(a), tuple @ Value::Tuple(_)) => map(tuple, |b| f(a, b)),
        (a, b) => unreachable!("the checker allowed {a} and {b} in arithmetic"),
    };
    stack.push(result);
}

fn compare(stack: &mut Vec<Value>, f: impl Fn(f64, f64) -> bool) {
    let b = number(stack);
    let a = number(stack);
    stack.push(Value::Bool(f(a, b)));
}
