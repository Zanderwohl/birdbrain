//! Walks a [`Plan`] in order, asking the host to evaluate each node, and keeps what each node
//! produced and the names it bound.
//!
//! Birdbrain never sees what a node is. The [`Host`] (a closure will do) gets a [`Ctx`] holding the
//! outputs of the nodes above, and a [`Scope`] of the names bound so far to compile expressions
//! against, and returns the node's output and, for a node that defines a name, what the name is
//! bound to. A host may also keep state of its own that every node writes into.
//!
//! A node is not evaluated when it is out of order or something it depends on was not evaluated;
//! it gets a [`Problem`] instead, and the rest of the list still evaluates. What a failure leaves
//! behind is the [`Store`]'s [`Mode`].

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::compile::{Angles, Env, Param, Program, Types, compile};
use crate::error::{Error, ErrorKind};
use crate::parse::parse;
use crate::plan::{OrderProblem, Plan};
use crate::run::evaluate;
use crate::value::{Member, Type, Value};

/// The host's inputs: Numbers every expression may read by name, given anew to each evaluation,
/// such as the time. Each is a slot, numbered in the order given. Also the unit of angles.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inputs {
    names: Vec<String>,
    values: Vec<f64>,
    angles: Angles,
}

impl Inputs {
    /// A name given twice keeps its first slot and its last value.
    pub fn new<S: Into<String>>(pairs: impl IntoIterator<Item = (S, f64)>) -> Inputs {
        let mut inputs = Inputs::default();
        for (name, value) in pairs {
            let name = name.into();
            match inputs.names.iter().position(|n| *n == name) {
                Some(slot) => inputs.values[slot] = value,
                None => {
                    inputs.names.push(name);
                    inputs.values.push(value);
                }
            }
        }
        inputs
    }

    /// The unit the library's trigonometry takes and gives, radians unless set.
    pub fn with_angles(mut self, angles: Angles) -> Inputs {
        self.angles = angles;
        self
    }

    pub fn angles(&self) -> Angles {
        self.angles
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn values(&self) -> &[f64] {
        &self.values
    }

    pub fn slot(&self, name: &str) -> Option<u16> {
        self.names
            .iter()
            .position(|n| n == name)
            .and_then(|slot| u16::try_from(slot).ok())
    }

    pub fn get(&self, name: &str) -> Option<f64> {
        Some(self.values[self.slot(name)? as usize])
    }

    /// False for a name that is not an input.
    pub fn set(&mut self, name: &str, value: f64) -> bool {
        match self.slot(name) {
            Some(slot) => {
                self.values[slot as usize] = value;
                true
            }
            None => false,
        }
    }
}

impl Env for Inputs {
    fn input(&self, name: &str) -> Option<u16> {
        self.slot(name)
    }

    fn angles(&self) -> Angles {
        self.angles
    }

    fn value(&self, _: &str) -> Option<&Value> {
        None
    }

    fn function(&self, _: &str) -> Option<&Arc<Program>> {
        None
    }
}

/// What a name is bound to: a value, or a function Variable's program, which is called and never
/// read as a value.
#[derive(Debug, Clone, PartialEq)]
pub enum Bound {
    Value(Value),
    Function(Arc<Program>),
    /// Read only for its members, by their chains: `hall.min` is the member `[Name("min")]`.
    Object(BTreeMap<Vec<Member>, Value>),
}

impl Bound {
    pub fn value(&self) -> Option<&Value> {
        match self {
            Bound::Value(value) => Some(value),
            Bound::Function(_) | Bound::Object(_) => None,
        }
    }

    pub fn function(&self) -> Option<&Arc<Program>> {
        match self {
            Bound::Function(program) => Some(program),
            Bound::Value(_) | Bound::Object(_) => None,
        }
    }
}

/// The inputs and the names bound so far, as an [`Env`] to compile against.
#[derive(Debug, Clone, Copy)]
pub struct Scope<'a> {
    inputs: &'a Inputs,
    bindings: &'a BTreeMap<String, Bound>,
}

impl<'a> Scope<'a> {
    pub fn new(inputs: &'a Inputs, bindings: &'a BTreeMap<String, Bound>) -> Scope<'a> {
        Scope { inputs, bindings }
    }

    pub fn inputs(&self) -> &'a Inputs {
        self.inputs
    }

    pub fn bound(&self, name: &str) -> Option<&'a Bound> {
        self.bindings.get(name)
    }

    /// `source`'s value. It may read the inputs and the names bound so far.
    pub fn value(&self, source: &str) -> Result<Value, Error> {
        let program = compile(&parse(source)?, &[], self)?;
        evaluate(Arc::new(program), Vec::new(), self.inputs.values())
    }

    /// As [`Scope::value`], refusing a value of another type, as a field wanting one does.
    pub fn typed(&self, source: &str, ty: Type) -> Result<Value, Error> {
        let program = compile(&parse(source)?, &[], self)?;
        if program.ty() != ty {
            let found = program.ty();
            return Err(Error::at(
                ErrorKind::WrongType {
                    expected: ty,
                    found,
                },
                0..source.len(),
            ));
        }
        evaluate(Arc::new(program), Vec::new(), self.inputs.values())
    }

    /// `source` compiled as a function Variable's body, to bind as a [`Bound::Function`].
    pub fn function(&self, source: &str, params: &[Param]) -> Result<Arc<Program>, Error> {
        Ok(Arc::new(compile(&parse(source)?, params, self)?))
    }
}

impl Env for Scope<'_> {
    fn input(&self, name: &str) -> Option<u16> {
        self.inputs.slot(name)
    }

    fn angles(&self) -> Angles {
        self.inputs.angles
    }

    fn value(&self, name: &str) -> Option<&Value> {
        self.bindings.get(name)?.value()
    }

    fn function(&self, name: &str) -> Option<&Arc<Program>> {
        self.bindings.get(name)?.function()
    }

    fn is_object(&self, name: &str) -> bool {
        matches!(self.bindings.get(name), Some(Bound::Object(_)))
    }

    fn member(&self, name: &str, chain: &[Member]) -> Option<&Value> {
        match self.bindings.get(name)? {
            Bound::Object(members) => members.get(chain),
            _ => None,
        }
    }
}

impl Types for Scope<'_> {
    fn input(&self, name: &str) -> Option<u16> {
        self.inputs.slot(name)
    }

    fn angles(&self) -> Angles {
        self.inputs.angles
    }

    fn ty(&self, name: &str) -> Option<Type> {
        Some(self.bindings.get(name)?.value()?.ty())
    }

    fn is_object(&self, name: &str) -> bool {
        Env::is_object(self, name)
    }

    fn member_ty(&self, name: &str, chain: &[Member]) -> Option<Type> {
        Some(Env::member(self, name, chain)?.ty())
    }
}

/// What the host's callback is given for one node.
pub struct Ctx<'e, K, O> {
    key: &'e K,
    deps: &'e [K],
    outputs: &'e BTreeMap<K, O>,
    scope: Scope<'e>,
}

impl<'e, K: Ord, O> Ctx<'e, K, O> {
    pub fn key(&self) -> &'e K {
        self.key
    }

    /// What the node depends on, each evaluated: its `depends_on` and the definers of the names it
    /// reads.
    pub fn deps(&self) -> &'e [K] {
        self.deps
    }

    pub fn output(&self, key: &K) -> Option<&'e O> {
        self.outputs.get(key)
    }

    /// Every output so far: the nodes above, unless they failed and held nothing.
    pub fn outputs(&self) -> &'e BTreeMap<K, O> {
        self.outputs
    }

    pub fn scope(&self) -> Scope<'e> {
        self.scope
    }

    pub fn value(&self, source: &str) -> Result<Value, Error> {
        self.scope.value(source)
    }

    pub fn typed(&self, source: &str, ty: Type) -> Result<Value, Error> {
        self.scope.typed(source, ty)
    }

    pub fn function(&self, source: &str, params: &[Param]) -> Result<Arc<Program>, Error> {
        self.scope.function(source, params)
    }
}

/// What a node produced. `bound` is what the name it defines is bound to; a node that defines a
/// name and binds nothing leaves the name unbound below it.
#[derive(Debug, Clone, PartialEq)]
pub struct Done<O> {
    pub output: O,
    pub bound: Option<Bound>,
}

impl<O> Done<O> {
    pub fn new(output: O) -> Done<O> {
        Done {
            output,
            bound: None,
        }
    }

    pub fn binding(mut self, bound: Bound) -> Done<O> {
        self.bound = Some(bound);
        self
    }

    pub fn value(self, value: Value) -> Done<O> {
        self.binding(Bound::Value(value))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Problem<K, E> {
    Order(OrderProblem<K>),
    /// Depends on a node that was not evaluated: disabled, failed with nothing held, or itself
    /// blocked. A reader is blocked rather than falling back to an older definition of the name.
    Blocked(K),
    /// The host's callback refused it.
    Failed(E),
}

/// What a failure leaves behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// A node that fails produces nothing, and what depends on it is blocked.
    #[default]
    BestEffort,
    /// A node that fails keeps the output and binding it last produced without a problem, if it
    /// has one, so what depends on it still evaluates against that.
    Hold,
    /// Every evaluation is a transaction: the results are replaced only when every node evaluates
    /// without a problem. Otherwise the last complete results stay, marked stale, beside the new
    /// problems.
    AllOrNothing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Results<K, O, E> {
    pub outputs: BTreeMap<K, O>,
    /// What each node bound, kept after a later node of the same name rebinds it.
    pub bound: BTreeMap<K, Bound>,
    /// Which node each name is bound by at the end of the list.
    pub names: BTreeMap<String, K>,
    /// From the latest evaluation, whatever the mode.
    pub problems: BTreeMap<K, Problem<K, E>>,
    /// In [`Mode::AllOrNothing`], whether the outputs, bindings and names are from an earlier
    /// evaluation than the problems, because the latest one did not finish cleanly.
    pub stale: bool,
}

impl<K, O, E> Default for Results<K, O, E> {
    fn default() -> Self {
        Results {
            outputs: BTreeMap::new(),
            bound: BTreeMap::new(),
            names: BTreeMap::new(),
            problems: BTreeMap::new(),
            stale: false,
        }
    }
}

impl<K: Ord, O, E> Results<K, O, E> {
    /// What `name` is bound to at the end of the list.
    pub fn get(&self, name: &str) -> Option<&Bound> {
        self.bound.get(self.names.get(name)?)
    }

    pub fn value(&self, name: &str) -> Option<&Value> {
        self.get(name)?.value()
    }
}

/// What evaluates each node. A closure `FnMut(&Ctx<K, O>) -> Result<Done<O>, E>` is one.
pub trait Host<K, O, E> {
    fn evaluate(&mut self, ctx: &Ctx<K, O>) -> Result<Done<O>, E>;

    /// In [`Mode::Hold`], a node that failed has `output` from its last evaluation without a
    /// problem. Returns whether it stands in for the node, so what depends on it still evaluates. A
    /// host that keeps state of its own puts the output back into it here.
    fn hold(&mut self, _key: &K, _output: &O) -> bool {
        true
    }
}

impl<K, O, E, F: FnMut(&Ctx<K, O>) -> Result<Done<O>, E>> Host<K, O, E> for F {
    fn evaluate(&mut self, ctx: &Ctx<K, O>) -> Result<Done<O>, E> {
        self(ctx)
    }
}

/// The results of the latest evaluation, and what a failing node may hold.
#[derive(Debug, Clone)]
pub struct Store<K, O, E> {
    mode: Mode,
    results: Results<K, O, E>,
    /// In [`Mode::Hold`], each node's latest output and binding made without a problem.
    held: BTreeMap<K, (O, Option<Bound>)>,
}

impl<K: Ord + Clone, O: Clone, E: Clone> Default for Store<K, O, E> {
    fn default() -> Self {
        Store::new(Mode::default())
    }
}

impl<K: Ord + Clone, O: Clone, E: Clone> Store<K, O, E> {
    pub fn new(mode: Mode) -> Store<K, O, E> {
        Store {
            mode,
            results: Results::default(),
            held: BTreeMap::new(),
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Leaving [`Mode::Hold`] forgets what was held.
    pub fn set_mode(&mut self, mode: Mode) {
        if mode != Mode::Hold {
            self.held.clear();
        }
        self.mode = mode;
    }

    pub fn results(&self) -> &Results<K, O, E> {
        &self.results
    }

    /// Forgets the results and what was held.
    pub fn clear(&mut self) {
        self.results = Results::default();
        self.held.clear();
    }

    /// Evaluates the whole list and commits it.
    pub fn evaluate(
        &mut self,
        plan: &Plan<K>,
        inputs: &Inputs,
        host: &mut impl Host<K, O, E>,
    ) -> &Results<K, O, E> {
        let mut evaluation = self.begin(plan, inputs.clone());
        self.run(&mut evaluation, plan, host);
        self.commit(evaluation.finish(plan))
    }

    /// An evaluation of the whole list, to step a node at a time.
    pub fn begin(&self, plan: &Plan<K>, inputs: Inputs) -> Evaluation<K, O, E> {
        self.begin_to(plan, inputs, plan.len())
    }

    /// An evaluation of the first `end` nodes, as above a rollback bar.
    pub fn begin_to(&self, plan: &Plan<K>, inputs: Inputs, end: usize) -> Evaluation<K, O, E> {
        Evaluation {
            inputs,
            mode: self.mode,
            at: 0,
            end: end.min(plan.len()),
            outputs: BTreeMap::new(),
            bound: BTreeMap::new(),
            names: BTreeMap::new(),
            bindings: BTreeMap::new(),
            evaluated: BTreeSet::new(),
            problems: BTreeMap::new(),
            succeeded: Vec::new(),
        }
    }

    /// Evaluates the next node of `evaluation`, which must have begun on `plan`. False once there
    /// is none left.
    pub fn step(
        &self,
        evaluation: &mut Evaluation<K, O, E>,
        plan: &Plan<K>,
        host: &mut impl Host<K, O, E>,
    ) -> bool {
        evaluation.step(plan, &self.held, host)
    }

    /// Steps `evaluation` to its end.
    pub fn run(
        &self,
        evaluation: &mut Evaluation<K, O, E>,
        plan: &Plan<K>,
        host: &mut impl Host<K, O, E>,
    ) {
        while evaluation.step(plan, &self.held, host) {}
    }

    /// Takes in a finished evaluation according to the mode it began in.
    pub fn commit(&mut self, finished: Finished<K, O, E>) -> &Results<K, O, E> {
        let Finished {
            results,
            succeeded,
            keys,
            complete,
            mode,
        } = finished;
        if mode == Mode::Hold && self.mode == Mode::Hold {
            self.held.retain(|key, _| keys.contains(key));
            for key in succeeded {
                if let Some(output) = results.outputs.get(&key) {
                    let bound = results.bound.get(&key).cloned();
                    self.held.insert(key.clone(), (output.clone(), bound));
                }
            }
        }
        if mode == Mode::AllOrNothing && (!complete || !results.problems.is_empty()) {
            self.results.problems = results.problems;
            self.results.stale = true;
        } else {
            self.results = results;
        }
        &self.results
    }
}

/// An evaluation partway through, owning everything it has made, so it can be kept across frames.
/// Clone one to keep a checkpoint and go on from it later, so long as the plan and inputs it began
/// with still hold.
#[derive(Debug, Clone)]
pub struct Evaluation<K, O, E> {
    inputs: Inputs,
    mode: Mode,
    at: usize,
    end: usize,
    outputs: BTreeMap<K, O>,
    bound: BTreeMap<K, Bound>,
    names: BTreeMap<String, K>,
    bindings: BTreeMap<String, Bound>,
    evaluated: BTreeSet<K>,
    problems: BTreeMap<K, Problem<K, E>>,
    succeeded: Vec<K>,
}

/// An evaluation that has stopped, for [`Store::commit`].
#[derive(Debug, Clone)]
pub struct Finished<K, O, E> {
    results: Results<K, O, E>,
    succeeded: Vec<K>,
    keys: BTreeSet<K>,
    /// Whether it reached the end it was asked to stop at.
    complete: bool,
    mode: Mode,
}

impl<K, O, E> Finished<K, O, E> {
    pub fn results(&self) -> &Results<K, O, E> {
        &self.results
    }

    pub fn is_complete(&self) -> bool {
        self.complete
    }
}

impl<K: Ord + Clone, O: Clone, E: Clone> Evaluation<K, O, E> {
    /// How many nodes have been stepped past.
    pub fn at(&self) -> usize {
        self.at
    }

    pub fn end(&self) -> usize {
        self.end
    }

    pub fn is_done(&self) -> bool {
        self.at >= self.end
    }

    /// Moves where it stops, never before where it is nor past the end of `plan`.
    pub fn set_end(&mut self, plan: &Plan<K>, end: usize) {
        self.end = end.clamp(self.at, plan.len().max(self.at));
    }

    pub fn inputs(&self) -> &Inputs {
        &self.inputs
    }

    pub fn outputs(&self) -> &BTreeMap<K, O> {
        &self.outputs
    }

    pub fn problems(&self) -> &BTreeMap<K, Problem<K, E>> {
        &self.problems
    }

    /// Whether `key` was evaluated, or held a result that stands in for it.
    pub fn evaluated(&self, key: &K) -> bool {
        self.evaluated.contains(key)
    }

    pub fn scope(&self) -> Scope<'_> {
        Scope::new(&self.inputs, &self.bindings)
    }

    fn step(
        &mut self,
        plan: &Plan<K>,
        held: &BTreeMap<K, (O, Option<Bound>)>,
        host: &mut impl Host<K, O, E>,
    ) -> bool {
        if self.is_done() {
            return false;
        }
        let Some(node) = plan.nodes().get(self.at) else {
            self.end = self.at;
            return false;
        };
        self.at += 1;
        if !node.enabled {
            return !self.is_done();
        }
        let result = if let Some(problem) = node.problems.first() {
            Err(Problem::Order(problem.clone()))
        } else if let Some(dep) = node.deps.iter().find(|dep| !self.evaluated.contains(dep)) {
            Err(Problem::Blocked(dep.clone()))
        } else {
            let ctx = Ctx {
                key: &node.key,
                deps: &node.deps,
                outputs: &self.outputs,
                scope: Scope::new(&self.inputs, &self.bindings),
            };
            host.evaluate(&ctx).map_err(Problem::Failed)
        };
        let key = node.key.clone();
        match result {
            Ok(Done { output, bound }) => {
                self.evaluated.insert(key.clone());
                self.outputs.insert(key.clone(), output);
                self.bind(&node.defines, &key, bound);
                self.succeeded.push(key);
            }
            Err(problem) => {
                self.problems.insert(key.clone(), problem);
                let held = (self.mode == Mode::Hold)
                    .then(|| held.get(&key))
                    .flatten()
                    .filter(|(output, _)| host.hold(&key, output));
                match held {
                    Some((output, bound)) => {
                        self.evaluated.insert(key.clone());
                        self.outputs.insert(key.clone(), output.clone());
                        self.bind(&node.defines, &key, bound.clone());
                    }
                    None => self.bind(&node.defines, &key, None),
                }
            }
        }
        !self.is_done()
    }

    fn bind(&mut self, defines: &Option<String>, key: &K, bound: Option<Bound>) {
        if let Some(name) = defines {
            match &bound {
                Some(b) => {
                    self.bindings.insert(name.clone(), b.clone());
                    self.names.insert(name.clone(), key.clone());
                }
                None => {
                    self.bindings.remove(name);
                    self.names.remove(name);
                }
            }
        }
        if let Some(bound) = bound {
            self.bound.insert(key.clone(), bound);
        }
    }

    /// Stops here. Unless it reached its end, [`Mode::AllOrNothing`] commits nothing from it.
    pub fn finish(self, plan: &Plan<K>) -> Finished<K, O, E> {
        let complete = self.is_done();
        let keys = plan.nodes().iter().map(|node| node.key.clone()).collect();
        Finished {
            results: Results {
                outputs: self.outputs,
                bound: self.bound,
                names: self.names,
                problems: self.problems,
                stale: false,
            },
            succeeded: self.succeeded,
            keys,
            complete,
            mode: self.mode,
        }
    }
}
