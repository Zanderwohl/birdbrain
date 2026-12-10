//! The order a host's list is evaluated in, and what each item depends on.
//!
//! A host describes each item of its list as a [`Node`]: a key of its own, the name it defines,
//! the names it reads and the keys it depends on directly. Birdbrain knows nothing else about
//! the items. A [`Plan`] resolves each name read to the nearest enabled node above that defines it,
//! so a node never sees itself or anything below it, and `x = x + 1` reads the `x` it replaces.
//! A dependency that is not above its reader is an [`OrderProblem`], so there is never a cycle.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use crate::builtin::{Builtin, CONSTANTS};

#[derive(Debug, Clone, PartialEq)]
pub struct Node<K> {
    pub key: K,
    /// A disabled node defines nothing and is not evaluated; a node that depends on it is blocked.
    pub enabled: bool,
    pub defines: Option<String>,
    /// Names its expressions read, from [`crate::names_read`]. Names that no node defines (inputs,
    /// library names, or mistakes the checker reports) depend on nothing.
    pub reads: BTreeSet<String>,
    /// Nodes it depends on whatever it reads, such as a point it is anchored to.
    pub depends_on: Vec<K>,
}

impl<K> Node<K> {
    pub fn new(key: K) -> Node<K> {
        Node {
            key,
            enabled: true,
            defines: None,
            reads: BTreeSet::new(),
            depends_on: Vec::new(),
        }
    }

    pub fn defining(mut self, name: impl Into<String>) -> Node<K> {
        self.defines = Some(name.into());
        self
    }

    pub fn reading<S: Into<String>>(mut self, names: impl IntoIterator<Item = S>) -> Node<K> {
        self.reads.extend(names.into_iter().map(Into::into));
        self
    }

    pub fn depending_on(mut self, keys: impl IntoIterator<Item = K>) -> Node<K> {
        self.depends_on.extend(keys);
        self
    }

    pub fn disabled(mut self) -> Node<K> {
        self.enabled = false;
        self
    }
}

/// Why a node cannot be evaluated where it stands in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrderProblem<K> {
    /// Depends on itself or on a node below it.
    NotAbove(K),
    /// Depends on a key the list does not hold.
    Missing(K),
    /// Reads a name that no node above defines and a node below does. A library name read above a
    /// node that takes it stays the library's, so it is never this.
    ReadsLater { name: String, by: K },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Planned<K> {
    pub key: K,
    pub enabled: bool,
    pub defines: Option<String>,
    /// Its `depends_on` and the definer of each name it reads, each once, in that order.
    pub deps: Vec<K>,
    /// Empty when it may be evaluated where it stands.
    pub problems: Vec<OrderProblem<K>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan<K> {
    nodes: Vec<Planned<K>>,
    index: BTreeMap<K, usize>,
}

/// Two nodes with one key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateKey<K>(pub K);

pub(crate) fn is_library(name: &str) -> bool {
    Builtin::named(name).is_some() || CONSTANTS.iter().any(|(constant, _)| *constant == name)
}

impl<K: Ord + Clone> Plan<K> {
    pub fn new(nodes: impl IntoIterator<Item = Node<K>>) -> Result<Plan<K>, DuplicateKey<K>> {
        let nodes: Vec<Node<K>> = nodes.into_iter().collect();
        let mut index = BTreeMap::new();
        for (at, node) in nodes.iter().enumerate() {
            if index.insert(node.key.clone(), at).is_some() {
                return Err(DuplicateKey(node.key.clone()));
            }
        }
        let mut defined: BTreeMap<String, K> = BTreeMap::new();
        let mut planned = Vec::with_capacity(nodes.len());
        for (at, node) in nodes.iter().enumerate() {
            let mut deps: Vec<K> = Vec::new();
            let mut problems = Vec::new();
            for key in &node.depends_on {
                match index.get(key) {
                    None => problems.push(OrderProblem::Missing(key.clone())),
                    Some(&i) if i >= at => problems.push(OrderProblem::NotAbove(key.clone())),
                    Some(_) => {}
                }
                if !deps.contains(key) {
                    deps.push(key.clone());
                }
            }
            for name in &node.reads {
                match defined.get(name) {
                    Some(key) => {
                        if !deps.contains(key) {
                            deps.push(key.clone());
                        }
                    }
                    None if is_library(name) => {}
                    None => {
                        let later = nodes[at + 1..]
                            .iter()
                            .find(|n| n.enabled && n.defines.as_deref() == Some(name.as_str()));
                        if let Some(later) = later {
                            problems.push(OrderProblem::ReadsLater {
                                name: name.clone(),
                                by: later.key.clone(),
                            });
                        }
                    }
                }
            }
            if node.enabled
                && let Some(name) = &node.defines
            {
                defined.insert(name.clone(), node.key.clone());
            }
            planned.push(Planned {
                key: node.key.clone(),
                enabled: node.enabled,
                defines: node.defines.clone(),
                deps,
                problems,
            });
        }
        Ok(Plan {
            nodes: planned,
            index,
        })
    }

    pub fn nodes(&self) -> &[Planned<K>] {
        &self.nodes
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn index_of(&self, key: &K) -> Option<usize> {
        self.index.get(key).copied()
    }

    pub fn get(&self, key: &K) -> Option<&Planned<K>> {
        self.nodes.get(self.index_of(key)?)
    }

    /// Whether every node may be evaluated where it stands.
    pub fn is_ordered(&self) -> bool {
        self.nodes.iter().all(|node| node.problems.is_empty())
    }

    /// Nodes that depend on `key` directly, in list order.
    pub fn dependants(&self, key: &K) -> Vec<K> {
        self.nodes
            .iter()
            .filter(|node| node.deps.contains(key))
            .map(|node| node.key.clone())
            .collect()
    }

    /// [`Plan::dependants`] of every node, built in one pass.
    pub fn readers(&self) -> BTreeMap<K, Vec<K>> {
        let mut readers: BTreeMap<K, Vec<K>> = BTreeMap::new();
        for node in &self.nodes {
            for dep in &node.deps {
                readers
                    .entry(dep.clone())
                    .or_default()
                    .push(node.key.clone());
            }
        }
        readers
    }

    /// `keys` and everything that depends on them, directly or not, in list order.
    pub fn downstream(&self, keys: impl IntoIterator<Item = K>) -> Vec<K> {
        let mut found: BTreeSet<K> = keys.into_iter().collect();
        for node in &self.nodes {
            if node.deps.iter().any(|dep| found.contains(dep)) {
                found.insert(node.key.clone());
            }
        }
        self.nodes
            .iter()
            .filter(|node| found.contains(&node.key))
            .map(|node| node.key.clone())
            .collect()
    }

    /// The indices `key` may be moved to: below everything it depends on and above everything that
    /// depends on it. Indices count the list with `key` taken out, which is where it lands.
    pub fn legal_range(&self, key: &K) -> Option<RangeInclusive<usize>> {
        let at = self.index_of(key)?;
        let deps = self.nodes[at]
            .deps
            .iter()
            .filter_map(|dep| self.index_of(dep));
        let dependants = self.dependants(key);
        let dependants = dependants.iter().filter_map(|dep| self.index_of(dep));
        Some(legal_range(self.len(), at, deps, dependants))
    }
}

/// The places an item at `at` in a list of `len` may move to, given the indices of what it depends
/// on and of what depends on it. Direct relations are enough: an indirect one lies beyond a direct
/// one. Indices count the list with the item taken out, which is where it lands.
pub fn legal_range(
    len: usize,
    at: usize,
    depends_on: impl IntoIterator<Item = usize>,
    dependants: impl IntoIterator<Item = usize>,
) -> RangeInclusive<usize> {
    let without = |i: usize| if i < at { i } else { i - 1 };
    let low = depends_on
        .into_iter()
        .map(|index| without(index) + 1)
        .max()
        .unwrap_or(0);
    let high = dependants
        .into_iter()
        .map(without)
        .fold(len.saturating_sub(1), usize::min);
    // An out-of-order list would give an inverted range, and `clamp` panics on one.
    low..=high.max(low)
}
