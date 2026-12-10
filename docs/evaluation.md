# Evaluating a list

A host has an ordered list of items: a map's features, a Locale's timeline, a graph's functions.
Some items define a name, and some read names or depend on other items directly. Birdbrain orders
and evaluates the list without knowing what an item is.

## Describing the list

Each item becomes a `Node`:

| field | meaning |
| --- | --- |
| `key` | the host's id for it; any `Ord + Clone` type |
| `enabled` | a disabled node defines nothing and is not evaluated |
| `defines` | the name it binds, if any |
| `reads` | the names its expressions read, from `names_read` |
| `depends_on` | keys it depends on whatever it reads, such as a point it is anchored to |

`Plan::new` takes the nodes in list order and refuses two with one key (`DuplicateKey`).

## Order

Each name a node reads resolves to the nearest enabled node **above** it that defines the name. A
node never sees itself or anything below it, so `x = x + 1` reads the `x` it replaces, and there is
never a cycle. A name no node above defines depends on nothing: it is an input, a library name, or
an unknown name the checker reports when the node is compiled.

A node's `deps` are its `depends_on` and the definer of each name it reads. Where the order does not
allow it, the node gets an `OrderProblem` and is not evaluated:

- `NotAbove(key)`: it depends on itself or on a node below it.
- `Missing(key)`: it depends on a key the list does not hold.
- `ReadsLater { name, by }`: it reads a name only a node below defines. A library name read above
  a node that takes it stays the library's, so it is never this.

`Plan::is_ordered` says whether every node may be evaluated where it stands. For editing the list:

- `dependants(key)` and `readers()`: what depends on a node directly.
- `downstream(keys)`: those keys and everything depending on them, in list order; what to rebuild
  after an edit.
- `legal_range(key)`: where a node may be dragged to, below what it depends on and above what
  depends on it. The free function `legal_range` answers the same from indices.

## Evaluating

A `Store` keeps the results between evaluations. `Store::evaluate(&plan, &inputs, &mut host)` walks
the plan in order. The host is a `Host`: a closure `FnMut(&Ctx<K, O>) -> Result<Done<O>, E>`, or a
type of the host's own, which may keep state that every node writes into, such as one product of the
whole list. For each enabled node that is in order and whose `deps` were all evaluated, it calls
`Host::evaluate` with a `Ctx`:

- `ctx.output(key)`: what a node above produced.
- `ctx.value(source)`, `ctx.typed(source, ty)`, `ctx.function(source, params)`: an expression
  compiled against the inputs and the names bound so far, and run.
- `ctx.scope()`: the same as an `Env` and `Types`, for the host's own `compile` or `check`.

The callback returns `Done { output, bound }`, or an error of the host's type. `bound` is what the
node's name is bound to: a `Bound::Value`, or a `Bound::Function` that later expressions call.

A node that is not evaluated gets a `Problem`:

- `Order(OrderProblem)`, from the plan.
- `Blocked(key)`: a dependency was not evaluated (disabled, failed, or blocked itself). A reader is
  blocked rather than falling back to an older definition of the name.
- `Failed(error)`: the callback refused it.

The rest of the list still evaluates.

`Results` holds every node's output, what each node bound (kept after a later node rebinds the name),
which node each name is bound by at the end, the problems of the latest evaluation, and `stale`.

## Modes

What a failure leaves behind is the store's `Mode`:

| mode | a node that fails | the results |
| --- | --- | --- |
| `BestEffort` | produces nothing; what depends on it is blocked | replaced every evaluation |
| `Hold` | keeps the output and binding it last produced without a problem, if any, so what depends on it still evaluates | replaced every evaluation |
| `AllOrNothing` | produces nothing; what depends on it is blocked | replaced only when every node evaluates without a problem |

`AllOrNothing` makes each edit a transaction. When an evaluation has any problem, the store keeps
the outputs, bindings and names of the last clean evaluation, takes the new problems beside them, and
sets `stale`, so a host can show what is wrong while everything else stays as it was. The next clean
evaluation replaces both and clears `stale`.

Leaving `Hold` forgets what was held. Before a held output stands in, `Host::hold` is called with
it: a host with state of its own puts the output back into that state there, and may return false
to decline, so the node stays failed and blocks what depends on it.

A host whose nodes write into state of its own keeps that state transactional itself: when
`Store::commit` returns results marked `stale`, it goes back to the state it had after the last
clean evaluation.

## Stepping

`Store::begin(&plan, inputs)` gives an `Evaluation`, and `Store::step(&mut evaluation, &plan,
&mut host)` evaluates one node of it, so a host can spread a long list across frames. An
`Evaluation` owns everything it has made and borrows nothing, so it can be kept in a resource
between frames; it must be stepped with the plan it began on. `begin_to(.., end)` stops after the
first `end` nodes, as above a rollback bar, and `set_end` moves that later. An `Evaluation` clones,
so one stopped partway is a checkpoint to go on from while the plan and inputs it began with still
hold. `finish(&plan)` gives a `Finished` for `Store::commit`. In `AllOrNothing` an evaluation that
did not reach its end commits nothing.
