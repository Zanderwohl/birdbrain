use std::collections::BTreeMap;

use crate::*;

/// A host's item: a Variable when it has a name, else a point at `source`'s value plus the point it
/// is anchored to, if any.
#[derive(Clone)]
struct Item {
    key: u32,
    name: Option<&'static str>,
    source: &'static str,
    anchor: Option<u32>,
    params: &'static [&'static str],
    enabled: bool,
}

fn var(key: u32, name: &'static str, source: &'static str) -> Item {
    Item {
        key,
        name: Some(name),
        source,
        anchor: None,
        params: &[],
        enabled: true,
    }
}

fn function(
    key: u32,
    name: &'static str,
    params: &'static [&'static str],
    source: &'static str,
) -> Item {
    Item {
        params,
        ..var(key, name, source)
    }
}

fn point(key: u32, source: &'static str, anchor: Option<u32>) -> Item {
    Item {
        key,
        name: None,
        source,
        anchor,
        params: &[],
        enabled: true,
    }
}

fn params(item: &Item) -> Vec<Param> {
    item.params
        .iter()
        .map(|name| Param {
            name: (*name).into(),
            ty: Type::Number,
        })
        .collect()
}

fn plan(items: &[Item]) -> Plan<u32> {
    Plan::new(items.iter().map(|item| Node {
        key: item.key,
        enabled: item.enabled,
        defines: item.name.map(String::from),
        reads: names_read(item.source, &params(item)),
        depends_on: item.anchor.into_iter().collect(),
    }))
    .unwrap()
}

fn inputs(t: f64) -> Inputs {
    Inputs::new([("t", t), ("year", 365.0)])
}

/// A Variable's output is its value; a point's is its offset plus its anchor's.
fn host(items: &[Item]) -> impl FnMut(&Ctx<u32, f64>) -> Result<Done<f64>, Error> + '_ {
    move |ctx| {
        let item = items.iter().find(|item| item.key == *ctx.key()).unwrap();
        if !item.params.is_empty() {
            let program = ctx.function(item.source, &params(item))?;
            return Ok(Done::new(0.0).binding(Bound::Function(program)));
        }
        let value = ctx.typed(item.source, Type::Number)?;
        let Value::Number(n) = value else {
            unreachable!()
        };
        match item.name {
            Some(_) => Ok(Done::new(n).value(value)),
            None => Ok(Done::new(
                n + item
                    .anchor
                    .map_or(0.0, |a| ctx.output(&a).copied().unwrap()),
            )),
        }
    }
}

fn run(store: &mut Store<u32, f64, Error>, items: &[Item], t: f64) -> Results<u32, f64, Error> {
    store
        .evaluate(&plan(items), &inputs(t), &mut host(items))
        .clone()
}

fn number(results: &Results<u32, f64, Error>, name: &str) -> Option<f64> {
    match results.value(name)? {
        Value::Number(n) => Some(*n),
        _ => None,
    }
}

#[test]
fn a_name_resolves_to_the_nearest_definer_above() {
    let items = [
        var(1, "x", "1"),
        var(2, "y", "x * 2"),
        var(3, "x", "x + 1"),
        var(4, "z", "x + y"),
    ];
    let plan = plan(&items);
    assert!(plan.is_ordered());
    assert_eq!(plan.get(&3).unwrap().deps, [1]);
    assert_eq!(plan.get(&4).unwrap().deps, [3, 2]);
    assert_eq!(plan.dependants(&1), [2, 3]);
    assert_eq!(plan.downstream([1]), [1, 2, 3, 4]);
    assert_eq!(plan.downstream([2]), [2, 4]);
    assert_eq!(plan.readers()[&2], [4]);

    let results = run(&mut Store::new(Mode::BestEffort), &items, 0.0);
    assert!(results.problems.is_empty());
    assert_eq!(number(&results, "x"), Some(2.0));
    assert_eq!(number(&results, "z"), Some(4.0));
    assert_eq!(
        results.bound[&1],
        Bound::Value(Value::Number(1.0)),
        "kept after x is rebound"
    );
    assert_eq!(results.names["x"], 3);
}

#[test]
fn a_dependency_that_is_not_above_is_an_order_problem() {
    let items = [
        var(1, "a", "b + sin(1)"),
        var(2, "b", "1"),
        point(3, "0", Some(3)),
        point(4, "0", Some(9)),
        var(5, "sin", "2"),
    ];
    let plan = plan(&items);
    let problems = |key: u32| plan.get(&key).unwrap().problems.clone();
    assert_eq!(
        problems(1),
        [OrderProblem::ReadsLater {
            name: "b".into(),
            by: 2
        }],
        "sin stays the library's"
    );
    assert_eq!(problems(3), [OrderProblem::NotAbove(3)]);
    assert_eq!(problems(4), [OrderProblem::Missing(9)]);
    assert!(!plan.is_ordered());
    assert_eq!(
        Plan::new([Node::new(1), Node::new(1)]),
        Err(DuplicateKey(1))
    );

    let results = run(&mut Store::new(Mode::BestEffort), &items, 0.0);
    assert_eq!(results.problems[&1], Problem::Order(problems(1)[0].clone()));
    assert_eq!(number(&results, "b"), Some(1.0));
}

#[test]
fn the_legal_range_keeps_a_node_between_what_it_reads_and_what_reads_it() {
    let items = [
        var(1, "a", "1"),
        var(2, "free", "5"),
        var(3, "b", "a"),
        var(4, "c", "b"),
        var(5, "d", "2"),
    ];
    let plan = plan(&items);
    assert_eq!(plan.legal_range(&3), Some(1..=2));
    assert_eq!(plan.legal_range(&2), Some(0..=4));
    assert_eq!(plan.legal_range(&1), Some(0..=1));
    assert_eq!(plan.legal_range(&9), None);
}

#[test]
fn inputs_and_host_outputs_reach_the_callback() {
    let items = [
        var(1, "rate", "2"),
        point(2, "rate * t / year", None),
        point(3, "1", Some(2)),
    ];
    let results = run(&mut Store::new(Mode::BestEffort), &items, 730.0);
    assert_eq!(results.outputs[&2], 4.0);
    assert_eq!(results.outputs[&3], 5.0);
}

#[test]
fn function_variables_are_bound_and_called() {
    let items = [
        var(1, "melt", "0.5"),
        function(2, "sea", &["ice"], "(100 - ice) * 2 + melt"),
        var(3, "level", "sea(90)"),
    ];
    let results = run(&mut Store::new(Mode::BestEffort), &items, 0.0);
    assert!(results.problems.is_empty(), "{:?}", results.problems);
    assert_eq!(number(&results, "level"), Some(20.5));
    assert!(results.get("sea").unwrap().function().is_some());
}

#[test]
fn best_effort_blocks_readers_of_a_failure_without_falling_back() {
    let items = [
        var(1, "x", "1"),
        var(2, "x", "missing"),
        var(3, "y", "x + 1"),
        var(4, "z", "3"),
    ];
    let results = run(&mut Store::new(Mode::BestEffort), &items, 0.0);
    assert!(
        matches!(&results.problems[&2], Problem::Failed(e) if e.kind == ErrorKind::UnknownName("missing".into()))
    );
    assert_eq!(results.problems[&3], Problem::Blocked(2));
    assert_eq!(
        number(&results, "x"),
        None,
        "the failed definition leaves x unbound, not the old one"
    );
    assert_eq!(number(&results, "z"), Some(3.0));
    assert!(!results.stale);
}

#[test]
fn a_disabled_node_defines_nothing_and_blocks_what_anchors_to_it() {
    let mut items = vec![
        var(1, "x", "1"),
        var(2, "x", "5"),
        var(3, "y", "x"),
        point(4, "1", Some(2)),
    ];
    items[1].enabled = false;
    let results = run(&mut Store::new(Mode::BestEffort), &items, 0.0);
    assert_eq!(number(&results, "y"), Some(1.0));
    assert_eq!(results.problems[&4], Problem::Blocked(2));
    assert!(!results.problems.contains_key(&2));
}

#[test]
fn hold_keeps_a_failures_last_good_result_for_its_readers() {
    let mut store = Store::new(Mode::Hold);
    let good = [
        var(1, "x", "4"),
        var(2, "y", "x * 2"),
        point(3, "1", Some(1)),
    ];
    run(&mut store, &good, 0.0);
    let broken = [var(1, "x", "4 +"), good[1].clone(), point(3, "1", Some(1))];
    let results = run(&mut store, &broken, 0.0);
    assert!(matches!(results.problems[&1], Problem::Failed(_)));
    assert_eq!(results.problems.len(), 1);
    assert_eq!(number(&results, "x"), Some(4.0));
    assert_eq!(number(&results, "y"), Some(8.0));
    assert_eq!(results.outputs[&3], 5.0);

    // Something never evaluated cleanly has nothing to hold.
    let new = [
        var(1, "x", "4 +"),
        good[1].clone(),
        var(5, "w", "nope"),
        var(6, "v", "w"),
    ];
    let results = run(&mut store, &new, 0.0);
    assert_eq!(results.problems[&6], Problem::Blocked(5));

    store.set_mode(Mode::BestEffort);
    let results = run(&mut store, &broken, 0.0);
    assert_eq!(results.problems[&2], Problem::Blocked(1));
}

#[test]
fn all_or_nothing_keeps_the_last_complete_results() {
    let mut store = Store::new(Mode::AllOrNothing);
    let first = [var(1, "x", "4"), var(2, "y", "x * 2"), point(3, "y", None)];
    let results = run(&mut store, &first, 0.0);
    assert!(!results.stale);
    assert_eq!(results.outputs[&3], 8.0);

    let edit = [
        var(1, "x", "5"),
        var(2, "y", "x * \"2\""),
        point(3, "y", None),
    ];
    let results = run(&mut store, &edit, 0.0);
    assert!(results.stale);
    assert!(matches!(results.problems[&2], Problem::Failed(_)));
    assert_eq!(results.problems[&3], Problem::Blocked(2));
    assert_eq!(
        number(&results, "x"),
        Some(4.0),
        "x evaluated, but the change is not taken in"
    );
    assert_eq!(results.outputs[&3], 8.0);

    let fixed = [var(1, "x", "5"), var(2, "y", "x * 2"), point(3, "y", None)];
    let results = run(&mut store, &fixed, 0.0);
    assert!(!results.stale && results.problems.is_empty());
    assert_eq!(results.outputs[&3], 10.0);
}

#[test]
fn all_or_nothing_commits_nothing_from_an_evaluation_stopped_early() {
    let mut store = Store::new(Mode::AllOrNothing);
    let items = [var(1, "x", "1"), var(2, "y", "2")];
    let plan = plan(&items);
    let mut evaluation = store.begin(&plan, inputs(0.0));
    store.step(&mut evaluation, &plan, &mut host(&items));
    let finished = evaluation.finish(&plan);
    assert!(!finished.is_complete());
    assert!(store.commit(finished).stale);
    assert!(store.results().outputs.is_empty());

    let mut above_the_bar = store.begin_to(&plan, inputs(0.0), 1);
    store.run(&mut above_the_bar, &plan, &mut host(&items));
    let results = store.commit(above_the_bar.finish(&plan));
    assert!(!results.stale);
    assert_eq!(results.outputs.keys().copied().collect::<Vec<_>>(), [1]);
}

#[test]
fn stepping_from_a_checkpoint_matches_one_run() {
    let items = [
        var(1, "a", "t"),
        var(2, "b", "a * 2"),
        var(3, "c", "b + a"),
        point(4, "c", None),
    ];
    let plan = plan(&items);
    let store: Store<u32, f64, Error> = Store::new(Mode::BestEffort);

    let mut checkpoint = store.begin_to(&plan, inputs(3.0), 2);
    store.run(&mut checkpoint, &plan, &mut host(&items));
    assert_eq!(checkpoint.at(), 2);
    assert_eq!(checkpoint.scope().value("b"), Ok(Value::Number(6.0)));
    let mut resumed = checkpoint.clone();
    resumed.set_end(&plan, plan.len());
    let mut steps = 0;
    while store.step(&mut resumed, &plan, &mut host(&items)) {
        steps += 1;
    }
    assert_eq!(steps, 1);

    let mut whole = store.begin(&plan, inputs(3.0));
    store.run(&mut whole, &plan, &mut host(&items));
    assert_eq!(
        resumed.finish(&plan).results(),
        whole.finish(&plan).results()
    );
}

/// A host whose nodes add into one total of its own, as a host's shared state would, and which
/// lets a held output stand in only when it is not zero.
struct Total {
    sum: f64,
    sources: BTreeMap<u32, &'static str>,
}

impl Host<u32, f64, Error> for Total {
    fn evaluate(&mut self, ctx: &Ctx<u32, f64>) -> Result<Done<f64>, Error> {
        let Value::Number(n) = ctx.typed(self.sources[ctx.key()], Type::Number)? else {
            unreachable!()
        };
        self.sum += n;
        Ok(Done::new(n))
    }

    fn hold(&mut self, _: &u32, output: &f64) -> bool {
        self.sum += output;
        *output != 0.0
    }
}

#[test]
fn a_host_puts_held_outputs_back_into_its_own_state() {
    let plan = Plan::new([Node::new(1), Node::new(2), Node::new(3).depending_on([2])]).unwrap();
    let mut store = Store::new(Mode::Hold);
    let total = |sources: [&'static str; 3]| Total {
        sum: 0.0,
        sources: BTreeMap::from([(1, sources[0]), (2, sources[1]), (3, sources[2])]),
    };
    let mut host = total(["2", "0", "1"]);
    store.evaluate(&plan, &inputs(0.0), &mut host);
    assert_eq!(host.sum, 3.0);

    let mut host = total(["2 +", "0", "1"]);
    let results = store.evaluate(&plan, &inputs(0.0), &mut host).clone();
    assert_eq!(host.sum, 3.0, "1 held its 2");
    assert_eq!(results.problems.len(), 1);

    let mut host = total(["2", "0 +", "1"]);
    let results = store.evaluate(&plan, &inputs(0.0), &mut host).clone();
    assert_eq!(
        results.problems[&3],
        Problem::Blocked(2),
        "2 held a zero, which it declined"
    );
}

#[test]
fn the_inputs_carry_the_unit_of_angles() {
    let plan = Plan::new([Node::new(1).defining("right")]).unwrap();
    let inputs = Inputs::default().with_angles(Angles::Degrees);
    let mut store = Store::new(Mode::BestEffort);
    let results = store.evaluate(&plan, &inputs, &mut |ctx: &Ctx<i32, ()>| {
        let value = ctx.value("cos(90) + sin(90)")?;
        Ok::<_, crate::Error>(Done::new(()).binding(Bound::Value(value)))
    });
    assert_eq!(results.value("right"), Some(&Value::Number(1.0)));
}
