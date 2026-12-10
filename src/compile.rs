//! Checks a parsed expression's types and turns it into postfix ops for [`crate::Run`].
//!
//! The Variables an expression names are read from the [`Env`] when it is compiled and become
//! literals, so a [`Program`] holds everything a run needs but its inputs, and never looks back at
//! the host. A function Variable it calls is held as its own compiled program, with what that one
//! named fixed as of its own place in the list.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::builtin::{Arity, Builtin, CONSTANTS};
use crate::error::{Error, ErrorKind};
use crate::parse::{Ast, BinOp, Node, NodeKind};
use crate::value::{Type, Value, is_valid_name};

/// One argument of a function Variable.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub ty: Type,
}

/// What the expression's names refer to. A name should have one binding at most; if it has more, an
/// input wins over a value and a value over a function, whether the name is read or called.
pub trait Env {
    /// The slot of a host input: a Number given to each [`crate::Run`] rather than fixed when
    /// compiling, such as the time. A host should refuse its input names for Variables.
    fn input(&self, _name: &str) -> Option<u16> {
        None
    }
    fn value(&self, name: &str) -> Option<&Value>;
    fn function(&self, name: &str) -> Option<&Arc<Program>>;
}

impl Env for () {
    fn value(&self, _: &str) -> Option<&Value> {
        None
    }

    fn function(&self, _: &str) -> Option<&Arc<Program>> {
        None
    }
}

/// Four bytes: the tag and at most a `u16`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Op {
    /// An entry of [`Program::literals`].
    Push(u16),
    /// A slot of the run's inputs.
    Input(u16),
    /// This program's argument, counted from the first.
    Arg(u8),
    Neg,
    Not,
    Add,
    Concat,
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
    /// Pops the else value, the then value and the condition, and pushes the one chosen.
    Select,
    /// Pops this many arguments.
    Call(Builtin, u8),
    /// An entry of [`Program::functions`], which pops its own number of arguments.
    CallFn(u16),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub(crate) ops: Vec<Op>,
    pub(crate) literals: Vec<Value>,
    pub(crate) functions: Vec<Arc<Program>>,
    pub(crate) params: Vec<Type>,
    pub(crate) ty: Type,
    /// One past the highest input slot this program or a function it calls reads.
    pub(crate) inputs: u16,
}

impl Program {
    pub fn ty(&self) -> Type {
        self.ty
    }

    pub fn params(&self) -> &[Type] {
        &self.params
    }

    /// How many input values a run of it must be given.
    pub fn inputs(&self) -> u16 {
        self.inputs
    }
}

/// `params` are empty unless the expression is a function Variable's body. It must read only the
/// type of a value from `env`, never the value itself, since [`check`] compiles against stand-ins.
pub fn compile(ast: &Ast, params: &[Param], env: &impl Env) -> Result<Program, Error> {
    for (i, p) in params.iter().enumerate() {
        if !is_valid_name(&p.name) || env.input(&p.name).is_some() {
            return Err(Error::run(ErrorKind::BadParamName(p.name.clone())));
        }
        if params[..i].iter().any(|q| q.name == p.name) {
            return Err(Error::run(ErrorKind::DuplicateParam(p.name.clone())));
        }
    }
    if params.len() > u8::MAX as usize {
        return Err(Error::run(ErrorKind::TooLarge));
    }
    let mut c = Compiler {
        env,
        params,
        ops: Vec::new(),
        literals: Vec::new(),
        functions: Vec::new(),
        function_index: BTreeMap::new(),
        inputs: 0,
    };
    let ty = c.node(&ast.root)?;
    let inputs = c
        .functions
        .iter()
        .map(|f| f.inputs)
        .fold(c.inputs, u16::max);
    Ok(Program {
        ops: c.ops,
        literals: c.literals,
        functions: c.functions,
        params: params.iter().map(|p| p.ty).collect(),
        ty,
        inputs,
    })
}

/// The type of each name's value, for [`check`].
pub trait Types {
    /// As [`Env::input`].
    fn input(&self, _name: &str) -> Option<u16> {
        None
    }
    fn ty(&self, name: &str) -> Option<Type>;
}

impl Types for () {
    fn ty(&self, _: &str) -> Option<Type> {
        None
    }
}

/// The type `ast` gives, checked against types alone. It compiles against a stand-in value of each
/// name's type, so it accepts exactly what [`compile`] does, without a second set of type rules.
pub fn check(ast: &Ast, params: &[Param], types: &impl Types) -> Result<Type, Error> {
    compile(ast, params, &StandIns(types)).map(|program| program.ty)
}

static NUMBER: Value = Value::Number(0.0);
static TEXT: Value = Value::Text(String::new());
static BOOL: Value = Value::Bool(false);

struct StandIns<'a, T>(&'a T);

impl<T: Types> Env for StandIns<'_, T> {
    fn input(&self, name: &str) -> Option<u16> {
        self.0.input(name)
    }

    fn value(&self, name: &str) -> Option<&Value> {
        self.0.ty(name).map(|ty| match ty {
            Type::Number => &NUMBER,
            Type::Text => &TEXT,
            Type::Bool => &BOOL,
        })
    }

    fn function(&self, _: &str) -> Option<&Arc<Program>> {
        None
    }
}

struct Compiler<'a, E> {
    env: &'a E,
    params: &'a [Param],
    ops: Vec<Op>,
    literals: Vec<Value>,
    functions: Vec<Arc<Program>>,
    function_index: BTreeMap<String, u16>,
    inputs: u16,
}

impl<E: Env> Compiler<'_, E> {
    fn push(&mut self, value: Value, node: &Node) -> Result<Type, Error> {
        let index = u16::try_from(self.literals.len())
            .map_err(|_| Error::at(ErrorKind::TooLarge, node.span.clone()))?;
        let ty = value.ty();
        self.literals.push(value);
        self.ops.push(Op::Push(index));
        Ok(ty)
    }

    fn typed(&mut self, node: &Node, expected: Type) -> Result<(), Error> {
        let found = self.node(node)?;
        if found != expected {
            return Err(Error::at(
                ErrorKind::WrongType { expected, found },
                node.span.clone(),
            ));
        }
        Ok(())
    }

    fn node(&mut self, node: &Node) -> Result<Type, Error> {
        match &node.kind {
            NodeKind::Number(n) => self.push(Value::Number(*n), node),
            NodeKind::Text(t) => self.push(Value::Text(t.clone()), node),
            NodeKind::Bool(b) => self.push(Value::Bool(*b), node),
            NodeKind::Name(name) => self.name(name, node),
            NodeKind::Call { name, args } => self.call(name, args, node),
            NodeKind::Neg(a) => {
                self.typed(a, Type::Number)?;
                self.ops.push(Op::Neg);
                Ok(Type::Number)
            }
            NodeKind::Not(a) => {
                self.typed(a, Type::Bool)?;
                self.ops.push(Op::Not);
                Ok(Type::Bool)
            }
            NodeKind::Binary(op, a, b) => self.binary(*op, a, b, node),
            NodeKind::If(cond, then, other) => {
                self.typed(cond, Type::Bool)?;
                let left = self.node(then)?;
                let right = self.node(other)?;
                if left != right {
                    return Err(Error::at(
                        ErrorKind::Mismatch { left, right },
                        node.span.clone(),
                    ));
                }
                self.ops.push(Op::Select);
                Ok(left)
            }
        }
    }

    /// An argument, then an input, then a Variable, then a constant.
    fn name(&mut self, name: &str, node: &Node) -> Result<Type, Error> {
        if let Some(i) = self.params.iter().position(|p| p.name == name) {
            self.ops.push(Op::Arg(i as u8));
            return Ok(self.params[i].ty);
        }
        if let Some(slot) = self.env.input(name) {
            let past = slot
                .checked_add(1)
                .ok_or_else(|| Error::at(ErrorKind::TooLarge, node.span.clone()))?;
            self.inputs = self.inputs.max(past);
            self.ops.push(Op::Input(slot));
            return Ok(Type::Number);
        }
        if let Some(value) = self.env.value(name) {
            return self.push(value.clone(), node);
        }
        if self.env.function(name).is_some() || Builtin::named(name).is_some() {
            return Err(Error::at(
                ErrorKind::NotCalled(name.to_string()),
                node.span.clone(),
            ));
        }
        if let Some(&(_, n)) = CONSTANTS.iter().find(|(c, _)| *c == name) {
            return self.push(Value::Number(n), node);
        }
        Err(Error::at(
            ErrorKind::UnknownName(name.to_string()),
            node.span.clone(),
        ))
    }

    /// A function Variable, else a library function. Anything else of that name is not callable.
    fn call(&mut self, name: &str, args: &[Node], node: &Node) -> Result<Type, Error> {
        let span = || node.span.clone();
        let not_a_function = || Error::at(ErrorKind::NotAFunction(name.to_string()), span());
        if self.params.iter().any(|p| p.name == name) || self.env.input(name).is_some() {
            return Err(not_a_function());
        }
        if self.env.value(name).is_some() {
            return Err(not_a_function());
        }
        if let Some(f) = self.env.function(name) {
            let f = f.clone();
            if args.len() != f.params.len() {
                let expected = Arity::Exactly(f.params.len() as u8);
                return Err(Error::at(
                    ErrorKind::ArgCount {
                        expected,
                        found: args.len(),
                    },
                    span(),
                ));
            }
            for (arg, &ty) in args.iter().zip(&f.params) {
                self.typed(arg, ty)?;
            }
            let index = self.function(name, &f, node)?;
            self.ops.push(Op::CallFn(index));
            return Ok(f.ty);
        }
        let Some(b) = Builtin::named(name) else {
            let kind = match CONSTANTS.iter().any(|(c, _)| *c == name) {
                true => ErrorKind::NotAFunction(name.to_string()),
                false => ErrorKind::UnknownFunction(name.to_string()),
            };
            return Err(Error::at(kind, span()));
        };
        if !b.arity().accepts(args.len()) {
            let expected = b.arity();
            return Err(Error::at(
                ErrorKind::ArgCount {
                    expected,
                    found: args.len(),
                },
                span(),
            ));
        }
        let n = u8::try_from(args.len()).map_err(|_| Error::at(ErrorKind::TooLarge, span()))?;
        for (i, arg) in args.iter().enumerate() {
            match b.param(i) {
                Some(ty) => self.typed(arg, ty)?,
                None => {
                    self.node(arg)?;
                }
            }
        }
        self.ops.push(Op::Call(b, n));
        Ok(b.result())
    }

    fn function(&mut self, name: &str, f: &Arc<Program>, node: &Node) -> Result<u16, Error> {
        if let Some(&i) = self.function_index.get(name) {
            return Ok(i);
        }
        let index = u16::try_from(self.functions.len())
            .map_err(|_| Error::at(ErrorKind::TooLarge, node.span.clone()))?;
        self.functions.push(f.clone());
        self.function_index.insert(name.to_string(), index);
        Ok(index)
    }

    fn binary(&mut self, op: BinOp, a: &Node, b: &Node, node: &Node) -> Result<Type, Error> {
        let left = self.node(a)?;
        let right = self.node(b)?;
        let wrong = |expected: Type| {
            let (found, at) = if left != expected {
                (left, a)
            } else {
                (right, b)
            };
            Error::at(ErrorKind::WrongType { expected, found }, at.span.clone())
        };
        let mismatch = || Error::at(ErrorKind::Mismatch { left, right }, node.span.clone());
        let (op, ty) = match op {
            BinOp::Add => match (left, right) {
                (Type::Number, Type::Number) => (Op::Add, Type::Number),
                (Type::Text, Type::Text) => (Op::Concat, Type::Text),
                (Type::Bool, Type::Bool) => return Err(wrong(Type::Number)),
                _ => return Err(mismatch()),
            },
            BinOp::Eq | BinOp::Ne => {
                if left != right {
                    return Err(mismatch());
                }
                (if op == BinOp::Eq { Op::Eq } else { Op::Ne }, Type::Bool)
            }
            BinOp::And | BinOp::Or => {
                if left != Type::Bool || right != Type::Bool {
                    return Err(wrong(Type::Bool));
                }
                (if op == BinOp::And { Op::And } else { Op::Or }, Type::Bool)
            }
            _ => {
                if left != Type::Number || right != Type::Number {
                    return Err(wrong(Type::Number));
                }
                match op {
                    BinOp::Sub => (Op::Sub, Type::Number),
                    BinOp::Mul => (Op::Mul, Type::Number),
                    BinOp::Div => (Op::Div, Type::Number),
                    BinOp::Rem => (Op::Rem, Type::Number),
                    BinOp::Pow => (Op::Pow, Type::Number),
                    BinOp::Lt => (Op::Lt, Type::Bool),
                    BinOp::Le => (Op::Le, Type::Bool),
                    BinOp::Gt => (Op::Gt, Type::Bool),
                    BinOp::Ge => (Op::Ge, Type::Bool),
                    _ => unreachable!(),
                }
            }
        };
        self.ops.push(op);
        Ok(ty)
    }
}
