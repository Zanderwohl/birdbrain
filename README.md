# birdbrain

A small expression language with a resumable interpreter, and an evaluator for ordered lists of
named values. No engine, no threads, and the same results natively and in wasm.

```rust
use birdbrain::{Bound, Done, Inputs, Mode, Node, Plan, Store, Value, names_read};

// The host's items: (key, name, expression).
let items = [(1, "rate", "2"), (2, "grown", "rate * t"), (3, "label", "\"at \" + text(grown)")];

let plan = Plan::new(items.iter().map(|&(key, name, source)| {
    Node::new(key).defining(name).reading(names_read(source, &[]))
}))
.unwrap();

let mut store = Store::new(Mode::AllOrNothing);
let results = store.evaluate(&plan, &Inputs::new([("t", 10.0)]), &mut |ctx: &birdbrain::Ctx<_, ()>| {
    let (_, _, source) = items.iter().find(|item| item.0 == *ctx.key()).unwrap();
    let value = ctx.value(source)?;
    Ok::<_, birdbrain::Error>(Done::new(()).binding(Bound::Value(value)))
});
assert_eq!(results.value("label"), Some(&Value::Text("at 20".into())));
```

- [docs/language.md](docs/language.md): the grammar, types, library, interpreter and determinism.
- [docs/evaluation.md](docs/evaluation.md): describing a list, ordering it, evaluating it, and the
  three failure modes (`BestEffort`, `Hold`, `AllOrNothing`).

## Testing

```sh
cargo test
CARGO_TARGET_WASM32_WASIP1_RUNNER=wasmtime cargo test --target wasm32-wasip1
```

The second runs the bit-exact library test under wasm.
