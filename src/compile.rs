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
use crate::value::{Element, Member, TUPLE_LENGTHS, Type, Value, chain_text, is_valid_name};

/// One argument of a function Variable.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub ty: Type,
}

/// The unit the library's trigonometry takes and gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Angles {
    #[default]
    Radians,
    Degrees,
}

/// What the expression's names refer to. A name should have one binding at most; if it has more, an
/// input wins over a value and a value over a function, whether the name is read or called.
pub trait Env {
    /// The slot of a host input: a Number given to each [`crate::Run`] rather than fixed when
    /// compiling, such as the time. A host should refuse its input names for Variables.
    fn input(&self, _name: &str) -> Option<u16> {
        None
    }
    /// The unit `sin`, `cos`, `tan`, `asin`, `acos`, `atan` and `atan2` take and give.
    fn angles(&self) -> Angles {
        Angles::Radians
    }
    fn value(&self, name: &str) -> Option<&Value>;
    fn function(&self, name: &str) -> Option<&Arc<Program>>;
    /// Whether `name` is an object, read only for its members.
    fn is_object(&self, _name: &str) -> bool {
        false
    }
    /// The value of the object `name`'s member `chain`.
    fn member(&self, _name: &str, _chain: &[Member]) -> Option<&Value> {
        None
    }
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
    /// Pops this many scalars and pushes them as a tuple, the first popped last.
    Tuple(u8),
    /// Pops a tuple and pushes the components [`swizzle`] encodes.
    Swizzle(u16),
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
    /// Whether it or a function it calls draws from the host's [`crate::Random`].
    pub(crate) draws: bool,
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

    /// Whether a run of it needs a [`crate::Random`]: [`crate::Run::step_with`] rather than
    /// [`crate::Run::step`].
    pub fn draws(&self) -> bool {
        self.draws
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
    let draws = c.ops.iter().any(|op| matches!(op, Op::Call(b, _) if b.draws() > 0))
        || c.functions.iter().any(|f| f.draws);
    Ok(Program {
        ops: c.ops,
        literals: c.literals,
        functions: c.functions,
        params: params.iter().map(|p| p.ty).collect(),
        ty,
        inputs,
        draws,
    })
}

/// The type of each name's value, for [`check`].
pub trait Types {
    /// As [`Env::input`].
    fn input(&self, _name: &str) -> Option<u16> {
        None
    }
    /// As [`Env::angles`].
    fn angles(&self) -> Angles {
        Angles::Radians
    }
    fn ty(&self, name: &str) -> Option<Type>;
    /// As [`Env::is_object`].
    fn is_object(&self, _name: &str) -> bool {
        false
    }
    /// The type of the object `name`'s member `chain`.
    fn member_ty(&self, _name: &str, _chain: &[Member]) -> Option<Type> {
        None
    }
}

impl Types for () {
    fn ty(&self, _: &str) -> Option<Type> {
        None
    }
}

/// The type `ast` gives, checked against types alone. It compiles against a stand-in value of each
/// name's type, so it accepts exactly what [`compile`] does, without a second set of type rules.
pub fn check(ast: &Ast, params: &[Param], types: &impl Types) -> Result<Type, Error> {
    let stand_ins = StandIns {
        types,
        values: stand_in_types().map(Value::zero),
        bad: Value::Tuple(Vec::new()),
    };
    compile(ast, params, &stand_ins).map(|program| program.ty)
}

/// Every type a value can have: three scalars and a tuple of each length of each.
fn stand_in_types() -> [Type; 12] {
    let mut out = [Type::Number; 12];
    let mut i = 3;
    out[..3].copy_from_slice(&Type::ALL);
    for element in [Element::Number, Element::Text, Element::Bool] {
        for len in TUPLE_LENGTHS {
            out[i] = Type::Tuple(element, len as u8);
            i += 1;
        }
    }
    out
}

struct StandIns<'a, T> {
    types: &'a T,
    values: [Value; 12],
    /// For a type no value can have, such as a tuple of five, so it fails as [`ErrorKind::BadTuple`]
    /// rather than as an unknown name.
    bad: Value,
}

impl<T: Types> Env for StandIns<'_, T> {
    fn input(&self, name: &str) -> Option<u16> {
        self.types.input(name)
    }

    fn angles(&self) -> Angles {
        self.types.angles()
    }

    fn value(&self, name: &str) -> Option<&Value> {
        let ty = self.types.ty(name)?;
        Some(self.stand_in(ty))
    }

    fn function(&self, _: &str) -> Option<&Arc<Program>> {
        None
    }

    fn is_object(&self, name: &str) -> bool {
        self.types.is_object(name)
    }

    fn member(&self, name: &str, chain: &[Member]) -> Option<&Value> {
        let ty = self.types.member_ty(name, chain)?;
        Some(self.stand_in(ty))
    }
}

impl<T> StandIns<'_, T> {
    fn stand_in(&self, ty: Type) -> &Value {
        let found = self.values.iter().find(|value| value.ty() == ty);
        found.unwrap_or(&self.bad)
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
        if !value.is_well_formed() {
            return Err(Error::at(ErrorKind::BadTuple, node.span.clone()));
        }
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
            NodeKind::Tuple(items) => self.tuple(items, node),
            NodeKind::Component(..) | NodeKind::Index(..) if self.object_root(node).is_some() => {
                self.member(node)
            }
            NodeKind::Component(inner, letters) => self.component(inner, letters, node),
            NodeKind::Index(inner, _) => {
                let found = self.node(inner)?;
                Err(Error::at(ErrorKind::NotAnObject(found), node.span.clone()))
            }
            NodeKind::Neg(a) => {
                let found = self.node(a)?;
                if !found.is_numeric() {
                    let expected = Type::Number;
                    return Err(Error::at(
                        ErrorKind::WrongType { expected, found },
                        a.span.clone(),
                    ));
                }
                self.ops.push(Op::Neg);
                Ok(found)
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

    fn tuple(&mut self, items: &[Node], node: &Node) -> Result<Type, Error> {
        if !TUPLE_LENGTHS.contains(&items.len()) {
            return Err(Error::at(
                ErrorKind::TupleLength(items.len()),
                node.span.clone(),
            ));
        }
        let left = self.node(&items[0])?;
        let element = Element::of(left)
            .ok_or_else(|| Error::at(ErrorKind::NestedTuple, items[0].span.clone()))?;
        for item in &items[1..] {
            let right = self.node(item)?;
            if right != left {
                let kind = match Element::of(right) {
                    Some(_) => ErrorKind::Mismatch { left, right },
                    None => ErrorKind::NestedTuple,
                };
                return Err(Error::at(kind, item.span.clone()));
            }
        }
        self.ops.push(Op::Tuple(items.len() as u8));
        Ok(Type::Tuple(element, items.len() as u8))
    }

    /// The object a chain of `.name` and `[n]` reads from, if its root names one that no argument or
    /// input hides.
    fn object_root<'n>(&self, mut node: &'n Node) -> Option<&'n str> {
        loop {
            match &node.kind {
                NodeKind::Component(inner, _) | NodeKind::Index(inner, _) => node = inner,
                NodeKind::Name(name) => {
                    let hidden = self.params.iter().any(|p| p.name == *name)
                        || self.env.input(name).is_some();
                    return (!hidden && self.env.is_object(name)).then_some(name.as_str());
                }
                _ => return None,
            }
        }
    }

    /// The longest chain the object has as a member, then the letters after it as component reads.
    /// Kept out of `node`'s frame, which recurses once per level of the tree.
    #[inline(never)]
    fn member(&mut self, node: &Node) -> Result<Type, Error> {
        let mut steps: Vec<(Member, &Node)> = Vec::new();
        let mut at = node;
        let object = loop {
            match &at.kind {
                NodeKind::Component(inner, name) => {
                    steps.push((Member::Name(name.clone()), at));
                    at = inner;
                }
                NodeKind::Index(inner, index) => {
                    steps.push((Member::Index(*index), at));
                    at = inner;
                }
                NodeKind::Name(name) => break name.as_str(),
                _ => unreachable!("object_root found a name"),
            }
        };
        steps.reverse();
        let chain: Vec<Member> = steps.iter().map(|(member, _)| member.clone()).collect();
        let Some((length, value)) = (1..=chain.len())
            .rev()
            .find_map(|length| Some((length, self.env.member(object, &chain[..length])?.clone())))
        else {
            let kind = ErrorKind::NoMember {
                object: object.into(),
                member: chain_text(&chain).into(),
            };
            return Err(Error::at(kind, node.span.clone()));
        };
        let mut found = self.push(value, steps[length - 1].1)?;
        for (member, step) in &steps[length..] {
            found = match member {
                Member::Name(letters) => self.swizzle(found, letters, step)?,
                Member::Index(_) => {
                    let kind = ErrorKind::NoMember {
                        object: object.into(),
                        member: chain_text(&chain).into(),
                    };
                    return Err(Error::at(kind, step.span.clone()));
                }
            };
        }
        Ok(found)
    }

    fn component(&mut self, inner: &Node, letters: &str, node: &Node) -> Result<Type, Error> {
        let found = self.node(inner)?;
        self.swizzle(found, letters, node)
    }

    fn swizzle(&mut self, found: Type, letters: &str, node: &Node) -> Result<Type, Error> {
        let Some((element, len)) = found.tuple() else {
            return Err(Error::at(ErrorKind::NotATuple(found), node.span.clone()));
        };
        let no_component = || {
            let name = letters.to_string();
            Error::at(ErrorKind::NoComponent { name, len }, node.span.clone())
        };
        let mut indices = Vec::new();
        for letter in letters.chars() {
            let index = "xyzw".find(letter).ok_or_else(no_component)?;
            if index >= len as usize || indices.len() == 4 {
                return Err(no_component());
            }
            indices.push(index as u8);
        }
        self.ops.push(Op::Swizzle(swizzle::encode(&indices)));
        Ok(match indices.len() {
            1 => element.ty(),
            n => Type::Tuple(element, n as u8),
        })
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
        if self.env.is_object(name) {
            return Err(Error::at(
                ErrorKind::ObjectAsValue(name.to_string()),
                node.span.clone(),
            ));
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
        if self.env.is_object(name) {
            return Err(Error::at(
                ErrorKind::ObjectAsValue(name.to_string()),
                span(),
            ));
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
        let mut types = Vec::with_capacity(args.len());
        for arg in args {
            types.push(self.node(arg)?);
        }
        let ty = b
            .check(&types)
            .map_err(|(i, kind)| Error::at(kind, args[i].span.clone()))?;
        let degrees = self.env.angles() == Angles::Degrees;
        let b = match degrees {
            true => b.in_degrees(),
            false => b,
        };
        self.ops.push(Op::Call(b, n));
        if degrees && b.gives_an_angle() {
            self.ops.push(Op::Call(Builtin::Degrees, 1));
        }
        Ok(ty)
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
        let not_numeric = || {
            let (found, at) = if left.is_numeric() {
                (right, b)
            } else {
                (left, a)
            };
            let expected = Type::Number;
            Error::at(ErrorKind::WrongType { expected, found }, at.span.clone())
        };
        let (op, ty) = match op {
            BinOp::Add => match (left, right) {
                (Type::Text, Type::Text) => (Op::Concat, Type::Text),
                _ if left == right && left.is_numeric() => (Op::Add, left),
                _ if left == right => return Err(not_numeric()),
                _ => return Err(mismatch()),
            },
            BinOp::Sub => match (left, right) {
                _ if left == right && left.is_numeric() => (Op::Sub, left),
                _ if left.is_numeric() && right.is_numeric() => return Err(mismatch()),
                _ => return Err(not_numeric()),
            },
            // A tuple times a tuple could mean three things, so it is refused.
            BinOp::Mul | BinOp::Div => match (left, right) {
                (Type::Number, Type::Number) => (Self::scale(op), Type::Number),
                (Type::Tuple(Element::Number, _), Type::Number) => (Self::scale(op), left),
                (Type::Number, Type::Tuple(Element::Number, _)) if op == BinOp::Mul => {
                    (Op::Mul, right)
                }
                _ if left.is_numeric() && right.is_numeric() => {
                    let (expected, found) = (Type::Number, right);
                    return Err(Error::at(
                        ErrorKind::WrongType { expected, found },
                        b.span.clone(),
                    ));
                }
                _ => return Err(not_numeric()),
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

    fn scale(op: BinOp) -> Op {
        if op == BinOp::Mul { Op::Mul } else { Op::Div }
    }
}

/// A component read packed into a `u16`: the count (1 to 4) in the low three bits, then two bits
/// per index.
pub(crate) mod swizzle {
    pub fn encode(indices: &[u8]) -> u16 {
        let mut code = indices.len() as u16;
        for (i, &index) in indices.iter().enumerate() {
            code |= (index as u16) << (3 + 2 * i);
        }
        code
    }

    pub fn decode(code: u16) -> impl Iterator<Item = usize> {
        let len = (code & 0b111) as usize;
        (0..len).map(move |i| ((code >> (3 + 2 * i)) & 0b11) as usize)
    }
}
