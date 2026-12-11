use std::collections::BTreeMap;
use std::sync::Arc;

use crate::*;

#[derive(Default)]
struct Scope {
    values: BTreeMap<String, Value>,
    functions: BTreeMap<String, Arc<Program>>,
}

/// Slot 0 is `t`, slot 1 is `year`, as a host would declare them.
impl Env for Scope {
    fn input(&self, name: &str) -> Option<u16> {
        ["t", "year"]
            .iter()
            .position(|n| *n == name)
            .map(|slot| slot as u16)
    }

    fn value(&self, name: &str) -> Option<&Value> {
        self.values.get(name)
    }

    fn function(&self, name: &str) -> Option<&Arc<Program>> {
        self.functions.get(name)
    }
}

impl Scope {
    fn with(mut self, name: &str, value: Value) -> Scope {
        self.values.insert(name.into(), value);
        self
    }

    fn define(mut self, name: &str, params: &[(&str, Type)], src: &str) -> Scope {
        let params: Vec<_> = params
            .iter()
            .map(|&(n, ty)| Param { name: n.into(), ty })
            .collect();
        let program = compile(&parse(src).unwrap(), &params, &self).unwrap();
        self.functions.insert(name.into(), Arc::new(program));
        self
    }
}

const INPUTS: &[f64] = &[10.0 * 31_557_600.0, 31_557_600.0];

fn program(src: &str, env: &Scope) -> Result<Arc<Program>, Error> {
    Ok(Arc::new(compile(&parse(src)?, &[], env)?))
}

fn eval_in(src: &str, env: &Scope) -> Result<Value, Error> {
    evaluate(program(src, env)?, Vec::new(), INPUTS)
}

fn eval(src: &str) -> Value {
    eval_in(src, &Scope::default()).unwrap()
}

fn num(src: &str) -> f64 {
    match eval(src) {
        Value::Number(n) => n,
        v => panic!("{src} gave {v}"),
    }
}

fn error(src: &str, env: &Scope) -> ErrorKind {
    eval_in(src, env).unwrap_err().kind
}

#[test]
fn ops_are_four_bytes() {
    assert_eq!(size_of::<compile::Op>(), 4);
}

#[test]
fn arithmetic() {
    assert_eq!(num("-2^2"), 4.0);
    assert_eq!(num("2^3^2"), 512.0);
    assert_eq!(num("2^-1"), 0.5);
    assert_eq!(num("7 % 3 + 10 / 4 - 1"), 2.5);
    assert_eq!(num("-7 % 3"), -1.0);
    assert_eq!(num("(1 + 2) * 3"), 9.0);
}

#[test]
fn logic_comparison_and_choice() {
    assert_eq!(eval("1 < 2 and not (2 <= 1) or false"), Value::Bool(true));
    assert_eq!(
        eval(r#""a" == "a" and 1 != 2 and true == true"#),
        Value::Bool(true)
    );
    assert_eq!(num("if 1 > 2 then 10 else if 2 > 1 then 20 else 30"), 20.0);
    assert_eq!(eval(r#""Old " + "Road""#), Value::Text("Old Road".into()));
}

#[test]
fn inputs_and_constants() {
    assert_eq!(num("t / year"), 10.0);
    assert_eq!(num("pi"), std::f64::consts::PI);
}

#[test]
fn a_run_needs_every_input_its_program_reads() {
    let env = Scope::default().define("f", &[], "year * 2");
    let p = program("1 + f()", &env).unwrap();
    assert_eq!(p.inputs(), 2);
    let short = Run::new(p.clone(), Vec::new(), &[1.0]).unwrap_err().kind;
    assert_eq!(
        short,
        ErrorKind::MissingInputs {
            needed: 2,
            found: 1
        }
    );
    assert_eq!(program("1", &env).unwrap().inputs(), 0);
}

#[test]
fn library() {
    assert_eq!(num("min(3, 1, 2) + max(4) + max(-0, 0)"), 5.0);
    assert_eq!(num("clamp(12, 0, 10) + clamp(-1, 0, 10)"), 10.0);
    assert_eq!(num("lerp(10, 20, 0.25)"), 12.5);
    assert_eq!(num("inverse_lerp(10, 20, 15)"), 0.5);
    assert_eq!(num("smoothstep(0, 1, 0.5)"), 0.5);
    assert_eq!(num("step(1, 0.5) + step(1, 1)"), 1.0);
    assert_eq!(
        num("sign(-3) + sign(0) + abs(-2) + fract(2.75) + fract(-0.25)"),
        2.5
    );
    assert_eq!(
        num("floor(-1.5) + ceil(1.2) + round(2.5) + trunc(-1.7)"),
        2.0
    );
    assert_eq!(num("degrees(radians(90))"), 90.0);
    assert_eq!(
        num("sqrt(16) + cbrt(27) + pow(2, 10) + hypot(3, 4)"),
        1036.0
    );
    assert!((num("ln(exp(2)) + log2(8) + log10(1000)") - 8.0).abs() < 1e-15);
    assert!((num("sin(pi / 2) + cos(0) + atan2(1, 1) * 4 / pi") - 3.0).abs() < 1e-15);
    assert_eq!(
        eval("text(1.5) + text(true) + text(\"!\")"),
        Value::Text("1.5true!".into())
    );
}

#[test]
fn variables_are_read_from_the_env() {
    let env = Scope::default()
        .with("rate", Value::Number(2.0))
        .with("offset", Value::Number(1.0))
        .with("old", Value::Bool(true));
    let src = "clamp(rate * t / year + offset, 0, 15)";
    assert_eq!(eval_in(src, &env), Ok(Value::Number(15.0)));
    assert_eq!(
        eval_in("if old then 1 else 2", &env),
        Ok(Value::Number(1.0))
    );
}

#[test]
fn function_variables() {
    let env = Scope::default()
        .with("melt", Value::Number(0.5))
        .define("ice_mass", &[], "100 - melt * t / year")
        .define("sea_level", &[("ice", Type::Number)], "(100 - ice) * 2")
        .define(
            "name",
            &[("old", Type::Bool), ("base", Type::Text)],
            r#"if old then base else base + " Avenue""#,
        );
    assert_eq!(
        eval_in("sea_level(ice_mass())", &env),
        Ok(Value::Number(10.0))
    );
    assert_eq!(
        eval_in("sea_level(90) + sea_level(80)", &env),
        Ok(Value::Number(60.0))
    );
    assert_eq!(
        eval_in(r#"name(t < year, "Main")"#, &env),
        Ok(Value::Text("Main Avenue".into()))
    );

    let f = env.functions["sea_level"].clone();
    assert_eq!(
        evaluate(f.clone(), vec![Value::Number(95.0)], INPUTS),
        Ok(Value::Number(10.0))
    );
    let wrong = Run::new(f, vec![Value::Bool(true)], INPUTS)
        .unwrap_err()
        .kind;
    assert_eq!(
        wrong,
        ErrorKind::WrongType {
            expected: Type::Number,
            found: Type::Bool
        }
    );
}

#[test]
fn a_variable_or_function_replaces_a_library_name() {
    let env = Scope::default().with("pi", Value::Number(3.0)).define(
        "sin",
        &[("x", Type::Number)],
        "x + 1",
    );
    assert_eq!(eval_in("pi + sin(1)", &env), Ok(Value::Number(5.0)));
    let env = Scope::default().with("max", Value::Number(3.0));
    assert_eq!(
        error("max(1, 2)", &env),
        ErrorKind::NotAFunction("max".into())
    );
}

#[test]
fn type_errors_name_the_offending_part() {
    let env = Scope::default().define("f", &[("x", Type::Number)], "x");
    let at = |src: &str| {
        let e = eval_in(src, &env).unwrap_err();
        (e.kind, e.span)
    };
    let wrong = |expected, found| ErrorKind::WrongType { expected, found };
    let mismatch = |left, right| ErrorKind::Mismatch { left, right };
    assert_eq!(
        at("1 - true"),
        (wrong(Type::Number, Type::Bool), Some(4..8))
    );
    assert_eq!(
        at(r#"1 + "a""#),
        (mismatch(Type::Number, Type::Text), Some(0..7))
    );
    assert_eq!(
        at("true + true"),
        (wrong(Type::Number, Type::Bool), Some(0..4))
    );
    assert_eq!(
        at(r#""a" < "b""#),
        (wrong(Type::Number, Type::Text), Some(0..3))
    );
    assert_eq!(
        at("1 == true"),
        (mismatch(Type::Number, Type::Bool), Some(0..9))
    );
    assert_eq!(
        at("if 1 then 2 else 3"),
        (wrong(Type::Bool, Type::Number), Some(3..4))
    );
    assert_eq!(
        at(r#"if true then 2 else "x""#),
        (mismatch(Type::Number, Type::Text), Some(0..23))
    );
    assert_eq!(at("-true"), (wrong(Type::Number, Type::Bool), Some(1..5)));
    assert_eq!(at("not 1"), (wrong(Type::Bool, Type::Number), Some(4..5)));
    assert_eq!(
        at("sin(true)"),
        (wrong(Type::Number, Type::Bool), Some(4..8))
    );
    assert_eq!(at("f(true)"), (wrong(Type::Number, Type::Bool), Some(2..6)));
    assert_eq!(at("1 and true").0, wrong(Type::Bool, Type::Number));
}

#[test]
fn naming_errors() {
    let env = Scope::default()
        .with("x", Value::Number(1.0))
        .define("f", &[], "1");
    assert_eq!(error("y", &env), ErrorKind::UnknownName("y".into()));
    assert_eq!(error("g(1)", &env), ErrorKind::UnknownFunction("g".into()));
    assert_eq!(error("f", &env), ErrorKind::NotCalled("f".into()));
    assert_eq!(error("sin", &env), ErrorKind::NotCalled("sin".into()));
    assert_eq!(error("x(1)", &env), ErrorKind::NotAFunction("x".into()));
    assert_eq!(error("t(1)", &env), ErrorKind::NotAFunction("t".into()));
    assert_eq!(error("pi()", &env), ErrorKind::NotAFunction("pi".into()));
    let count = |expected, found| ErrorKind::ArgCount { expected, found };
    assert_eq!(error("f(1)", &env), count(Arity::Exactly(0), 1));
    assert_eq!(error("clamp(1, 2)", &env), count(Arity::Exactly(3), 2));
    assert_eq!(error("min()", &env), count(Arity::AtLeast(1), 0));

    let both = Scope::default()
        .with("f", Value::Number(2.0))
        .define("f", &[], "1");
    assert_eq!(eval_in("f", &both), Ok(Value::Number(2.0)));
    assert_eq!(error("f()", &both), ErrorKind::NotAFunction("f".into()));
}

#[test]
fn bad_params() {
    let ast = parse("1").unwrap();
    let p = |name: &str| Param {
        name: name.into(),
        ty: Type::Number,
    };
    let kind = |params: &[Param]| compile(&ast, params, &()).unwrap_err().kind;
    assert_eq!(kind(&[p("if")]), ErrorKind::BadParamName("if".into()));
    let with_inputs = Scope::default();
    let input_named = compile(&ast, &[p("t")], &with_inputs).unwrap_err().kind;
    assert_eq!(input_named, ErrorKind::BadParamName("t".into()));
    assert_eq!(kind(&[p("2x")]), ErrorKind::BadParamName("2x".into()));
    assert_eq!(
        kind(&[p("x"), p("x")]),
        ErrorKind::DuplicateParam("x".into())
    );
}

#[test]
fn a_non_finite_result_is_an_error() {
    assert_eq!(error("1 / 0", &Scope::default()), ErrorKind::NotFinite);
    assert_eq!(error("sqrt(-1)", &Scope::default()), ErrorKind::NotFinite);
    assert_eq!(eval("1 / 0 > 1"), Value::Bool(true));
}

#[test]
fn a_run_pauses_and_resumes() {
    let env = Scope::default().define("f", &[("x", Type::Number)], "x * 2 + 1");
    let p = program("f(f(t / year)) + (if t > 0 then 1 else 0)", &env).unwrap();
    let whole = evaluate(p.clone(), Vec::new(), INPUTS).unwrap();
    let mut run = Run::new(p, Vec::new(), INPUTS).unwrap();
    let mut pauses = 0;
    let value = loop {
        match run.step(1).unwrap() {
            Status::Done(v) => break v,
            Status::Paused => pauses += 1,
        }
    };
    assert_eq!(value, whole);
    assert_eq!(value, Value::Number(44.0));
    assert_eq!(pauses + 1, run.steps());
    assert_eq!(run.step(5), Ok(Status::Done(value)));

    let mut kept = Run::new(program("1 + 2", &env).unwrap(), Vec::new(), INPUTS).unwrap();
    assert_eq!(kept.step(2), Ok(Status::Paused));
    let mut copy = kept.clone();
    assert_eq!(copy.step(10), Ok(Status::Done(Value::Number(3.0))));
    assert_eq!(kept.step(0), Ok(Status::Paused));
}

#[test]
fn runaway_work_is_stopped() {
    let mut env = Scope::default().define("f0", &[("x", Type::Number)], "x + 1");
    for i in 1..30 {
        let prev = format!("f{}", i - 1);
        env = env.define(
            &format!("f{i}"),
            &[("x", Type::Number)],
            &format!("{prev}(x) + {prev}(x)"),
        );
    }
    assert_eq!(error("f29(1)", &env), ErrorKind::TooManySteps);

    let mut env = Scope::default().define("s0", &[], r#""abcdefgh""#);
    for i in 1..20 {
        let prev = format!("s{}", i - 1);
        env = env.define(&format!("s{i}"), &[], &format!("{prev}() + {prev}()"));
    }
    assert_eq!(error("s19()", &env), ErrorKind::TextTooLong);
}

/// `libm`'s results, which must be the same on every platform. Run under wasm with
/// `CARGO_TARGET_WASM32_WASIP1_RUNNER=wasmtime cargo test --target wasm32-wasip1`.
#[test]
fn library_results_are_bit_exact() {
    let cases = [
        ("sin(1)", 0x3feaed548f090cee),
        ("cos(1)", 0x3fe14a280fb5068c),
        ("tan(1)", 0x3ff8eb245cbee3a6),
        ("asin(0.3)", 0x3fd380159e14f6ff),
        ("acos(0.3)", 0x3ff441f5ecbeef59),
        ("atan(3)", 0x3ff3fc176b7a8560),
        ("atan2(1, 3)", 0x3fd4978fa3269ee1),
        ("exp(0.5)", 0x3ffa61298e1e069c),
        ("ln(3)", 0x3ff193ea7aad030a),
        ("log2(3)", 0x3ff95c01a39fbd68),
        ("log10(3)", 0x3fde8927964fd5fd),
        ("pow(2, 0.5)", 0x3ff6a09e667f3bcd),
        ("2 ^ 0.3", 0x3ff3b2c47bff8329),
        ("cbrt(2)", 0x3ff428a2f98d728b),
        ("hypot(1, 2)", 0x4001e3779b97f4a8),
        ("sqrt(2)", 0x3ff6a09e667f3bcd),
    ];
    for (src, bits) in cases {
        assert_eq!(num(src).to_bits(), bits, "{src}");
    }
}

/// Breaks if checking by types alone accepts or refuses something compiling with values would not.
#[test]
fn types_alone_check_as_values_do() {
    struct Named(BTreeMap<&'static str, Type>);
    impl Types for Named {
        fn input(&self, name: &str) -> Option<u16> {
            ["t", "year"]
                .iter()
                .position(|n| *n == name)
                .map(|slot| slot as u16)
        }

        fn ty(&self, name: &str) -> Option<Type> {
            self.0.get(name).copied()
        }
    }
    let types = Named(BTreeMap::from([
        ("rate", Type::Number),
        ("town", Type::Text),
    ]));
    let ty = |src: &str| check(&parse(src).unwrap(), &[], &types);
    assert_eq!(ty("clamp(rate * t / year, 0, 1)"), Ok(Type::Number));
    assert_eq!(ty("town + \" Road\""), Ok(Type::Text));
    assert_eq!(ty("rate > 1"), Ok(Type::Bool));
    assert!(matches!(
        ty("town * 2").unwrap_err().kind,
        ErrorKind::WrongType { .. }
    ));
    assert!(matches!(
        ty("missing + 1").unwrap_err().kind,
        ErrorKind::UnknownName(_)
    ));
}

/// Breaks if `check` and `compile` disagree on an expression, which would happen if compiling came
/// to depend on a value rather than its type.
#[test]
fn check_agrees_with_compile() {
    struct Of<'a>(&'a Scope);
    impl Types for Of<'_> {
        fn input(&self, name: &str) -> Option<u16> {
            self.0.input(name)
        }

        fn ty(&self, name: &str) -> Option<Type> {
            self.0.values.get(name).map(Value::ty)
        }
    }
    let scope = Scope::default()
        .with("n", Value::Number(7.5))
        .with("town", Value::Text("Lowell".into()))
        .with("wet", Value::Bool(true));
    let sources = [
        "n * 2",
        "town + \" Road\"",
        "if wet then n else 0",
        "text(n) + town",
        "n > 1 and wet",
        "town * 2",
        "if n then 1 else 2",
        "missing",
        "min(n)",
        "clamp(n, 0)",
        "\"a\" == 1",
        "not town",
    ];
    for src in sources {
        let ast = parse(src).unwrap();
        let compiled = compile(&ast, &[], &scope).map(|program| program.ty());
        assert_eq!(check(&ast, &[], &Of(&scope)), compiled, "{src}");
    }
}

fn numbers(src: &str) -> Vec<f64> {
    eval(src)
        .as_numbers()
        .unwrap_or_else(|| panic!("{src} gave no tuple of numbers"))
}

fn ty(src: &str) -> Type {
    check(&parse(src).unwrap(), &[], &()).unwrap()
}

/// A host that declares degrees.
struct InDegrees;

impl Env for InDegrees {
    fn angles(&self) -> Angles {
        Angles::Degrees
    }

    fn value(&self, _: &str) -> Option<&Value> {
        None
    }

    fn function(&self, _: &str) -> Option<&Arc<Program>> {
        None
    }
}

fn degrees(src: &str) -> f64 {
    let program = compile(&parse(src).unwrap(), &[], &InDegrees).unwrap();
    match evaluate(Arc::new(program), Vec::new(), &[]).unwrap() {
        Value::Number(n) => n,
        v => panic!("{src} gave {v}"),
    }
}

#[test]
fn tuples_are_made_and_read() {
    assert_eq!(numbers("(1, 2, 3)"), [1.0, 2.0, 3.0]);
    assert_eq!(num("(1, 2, 3).y"), 2.0);
    assert_eq!(numbers("(1, 2, 3).xz"), [1.0, 3.0]);
    assert_eq!(numbers("(1, 2).yxx"), [2.0, 1.0, 1.0]);
    assert_eq!(eval(r#"("a", "b").y"#), Value::Text("b".into()));
    assert_eq!(ty("(true, false, true)"), Type::Tuple(Element::Bool, 3));
    assert_eq!(ty(r#"("a", "b").xy"#), Type::Tuple(Element::Text, 2));
    assert_eq!(
        num("-(1, 2).y^2"),
        4.0,
        "a component binds tighter than minus"
    );
    assert_eq!(eval("(1, 2)"), eval("(1, 2).xy"));
}

#[test]
fn a_tuple_is_two_to_four_of_one_scalar_type() {
    let env = Scope::default();
    assert_eq!(error("(1, 2, 3, 4, 5)", &env), ErrorKind::TupleLength(5));
    assert_eq!(
        error("(1, true)", &env),
        ErrorKind::Mismatch {
            left: Type::Number,
            right: Type::Bool
        }
    );
    assert_eq!(error("((1, 2), (3, 4))", &env), ErrorKind::NestedTuple);
    assert_eq!(error("(1, (2, 3))", &env), ErrorKind::NestedTuple);
    assert_eq!(
        error("(1, 2).w", &env),
        ErrorKind::NoComponent {
            name: "w".into(),
            len: 2
        }
    );
    assert_eq!(
        error("(1, 2).xa", &env),
        ErrorKind::NoComponent {
            name: "xa".into(),
            len: 2
        }
    );
    assert_eq!(
        error("(1, 2).xxxxx", &env),
        ErrorKind::NoComponent {
            name: "xxxxx".into(),
            len: 2
        }
    );
    assert_eq!(error("3.x", &env), ErrorKind::NotATuple(Type::Number));
}

#[test]
fn arithmetic_on_tuples_goes_component_by_component() {
    assert_eq!(numbers("(1, 2, 3) + (10, 20, 30)"), [11.0, 22.0, 33.0]);
    assert_eq!(numbers("(1, 2) - (1, 1)"), [0.0, 1.0]);
    assert_eq!(numbers("(1, 2) * 3"), [3.0, 6.0]);
    assert_eq!(numbers("3 * (1, 2)"), [3.0, 6.0]);
    assert_eq!(numbers("(3, 6) / 3"), [1.0, 2.0]);
    assert_eq!(numbers("-(1, -2)"), [-1.0, 2.0]);
    assert_eq!(eval("(1, 2) == (1, 2)"), Value::Bool(true));
    assert_eq!(eval(r#"("a", "b") != ("a", "c")"#), Value::Bool(true));
    assert_eq!(numbers("if true then (1, 2) else (3, 4)"), [1.0, 2.0]);

    let env = Scope::default();
    let pair = Type::Tuple(Element::Number, 2);
    let triple = Type::Tuple(Element::Number, 3);
    assert_eq!(
        error("(1, 2) * (3, 4)", &env),
        ErrorKind::WrongType {
            expected: Type::Number,
            found: pair
        },
        "a tuple times a tuple is refused"
    );
    assert_eq!(
        error("3 / (1, 2)", &env),
        ErrorKind::WrongType {
            expected: Type::Number,
            found: pair
        }
    );
    assert_eq!(
        error("(1, 2) + (1, 2, 3)", &env),
        ErrorKind::Mismatch {
            left: pair,
            right: triple
        }
    );
    assert_eq!(
        error("(1, 2) + 1", &env),
        ErrorKind::Mismatch {
            left: pair,
            right: Type::Number
        }
    );
    assert_eq!(
        error(r#"("a", "b") + ("c", "d")"#, &env),
        ErrorKind::WrongType {
            expected: Type::Number,
            found: Type::Tuple(Element::Text, 2)
        }
    );
    assert_eq!(
        error("(1, 2) < (3, 4)", &env),
        ErrorKind::WrongType {
            expected: Type::Number,
            found: pair
        }
    );
    assert_eq!(error("(1, 0) / 0", &env), ErrorKind::NotFinite);
}

#[test]
fn the_tuple_library() {
    assert_eq!(numbers("extend((1, 2), 3)"), [1.0, 2.0, 3.0]);
    assert_eq!(numbers("truncate((1, 2, 3))"), [1.0, 2.0]);
    assert_eq!(
        ty(r#"extend(("a", "b"), "c")"#),
        Type::Tuple(Element::Text, 3)
    );
    assert_eq!(num("length((3, 4))"), 5.0);
    assert_eq!(num("distance((1, 1), (4, 5))"), 5.0);
    assert_eq!(num("dot((1, 2, 3), (4, 5, 6))"), 32.0);
    assert_eq!(numbers("normalize((0, 3, 4))"), [0.0, 0.6, 0.8]);
    assert_eq!(numbers("cross((1, 0, 0), (0, 1, 0))"), [0.0, 0.0, 1.0]);
    assert_eq!(numbers("lerp((0, 10), (10, 20), 0.5)"), [5.0, 15.0]);
    assert_eq!(num("lerp(0, 10, 0.25)"), 2.5);
    assert_eq!(eval("text((1, 2))"), Value::Text("(1, 2)".into()));
    assert_eq!(eval(r#"text(("a", "b"))"#), Value::Text("(a, b)".into()));

    let env = Scope::default();
    assert_eq!(
        error("extend((1, 2, 3, 4), 5)", &env),
        ErrorKind::TupleLength(5)
    );
    assert_eq!(error("truncate((1, 2))", &env), ErrorKind::TupleLength(1));
    assert_eq!(
        error("extend((1, 2), true)", &env),
        ErrorKind::WrongType {
            expected: Type::Number,
            found: Type::Bool
        }
    );
    assert_eq!(error("length(3)", &env), ErrorKind::NotATuple(Type::Number));
    assert_eq!(
        error("cross((1, 0), (0, 1))", &env),
        ErrorKind::WrongType {
            expected: Type::Tuple(Element::Number, 3),
            found: Type::Tuple(Element::Number, 2)
        }
    );
    assert_eq!(
        error("dot((1, 2), (1, 2, 3))", &env),
        ErrorKind::WrongType {
            expected: Type::Tuple(Element::Number, 2),
            found: Type::Tuple(Element::Number, 3)
        }
    );
    assert_eq!(
        error("lerp((0, 1), 2, 0.5)", &env),
        ErrorKind::WrongType {
            expected: Type::Tuple(Element::Number, 2),
            found: Type::Number
        }
    );
    assert_eq!(error("normalize((0, 0))", &env), ErrorKind::NotFinite);
}

#[test]
fn a_host_reads_tuples_from_its_variables() {
    let env = Scope::default()
        .with("corner", Value::numbers(&[1.0, 0.0, 2.0]).unwrap())
        .with("story", Value::Number(4.0));
    assert_eq!(
        eval_in("corner + (0, story, 0)", &env).unwrap(),
        Value::numbers(&[1.0, 4.0, 2.0]).unwrap()
    );
    struct Typed;
    impl Types for Typed {
        fn ty(&self, name: &str) -> Option<Type> {
            (name == "corner").then_some(Type::Tuple(Element::Number, 3))
        }
    }
    assert_eq!(
        check(&parse("corner.xz").unwrap(), &[], &Typed).unwrap(),
        Type::Tuple(Element::Number, 2)
    );
    let env = Scope::default().define(
        "lift",
        &[("p", Type::Tuple(Element::Number, 2)), ("h", Type::Number)],
        "extend(p, h)",
    );
    assert_eq!(
        eval_in("lift((1, 2), 3).zyx", &env).unwrap(),
        Value::numbers(&[3.0, 2.0, 1.0]).unwrap()
    );
}

#[test]
fn a_host_may_declare_degrees() {
    assert_eq!(degrees("sin(90)"), 1.0);
    assert_eq!(degrees("cos(90)"), 0.0);
    assert_eq!(degrees("cos(180)"), -1.0);
    assert_eq!(degrees("asin(1)"), 90.0);
    assert_eq!(degrees("atan2(1, 0)"), 90.0);
    assert_eq!(
        degrees("degrees(pi)"),
        180.0,
        "the named conversions still convert"
    );
    assert!(
        (num("sin(pi / 2)") - 1.0).abs() < 1e-15,
        "radians stay the default"
    );
    let program = compile(&parse("tan(90)").unwrap(), &[], &InDegrees).unwrap();
    assert_eq!(
        evaluate(Arc::new(program), Vec::new(), &[])
            .unwrap_err()
            .kind,
        ErrorKind::NotFinite
    );
}

#[test]
fn a_malformed_tuple_from_a_host_is_refused() {
    let mixed = Value::Tuple(vec![Value::Number(1.0), Value::Text("a".into())]);
    let env = Scope::default()
        .with("mixed", mixed.clone())
        .with("empty", Value::Tuple(Vec::new()));
    assert_eq!(error("mixed + mixed", &env), ErrorKind::BadTuple);
    assert_eq!(error("empty", &env), ErrorKind::BadTuple);

    struct FiveLong;
    impl Types for FiveLong {
        fn ty(&self, name: &str) -> Option<Type> {
            (name == "p").then_some(Type::Tuple(Element::Number, 5))
        }
    }
    let checked = check(&parse("p").unwrap(), &[], &FiveLong);
    assert_eq!(checked.unwrap_err().kind, ErrorKind::BadTuple);

    let pair = Type::Tuple(Element::Number, 2);
    let program = compile(
        &parse("p").unwrap(),
        &[Param {
            name: "p".into(),
            ty: pair,
        }],
        &(),
    )
    .unwrap();
    let run = Run::new(Arc::new(program), vec![mixed], &[]);
    assert_eq!(run.unwrap_err().kind, ErrorKind::BadTuple);
}

#[test]
fn text_from_a_tuple_stays_under_the_limit() {
    let env = Scope::default()
        .with("long", Value::Text("x".repeat(TEXT_LIMIT / 2)))
        .define("four", &[("s", Type::Text)], "text((s, s, s, s))");
    assert_eq!(error("four(long)", &env), ErrorKind::TextTooLong);
}

mod objects {
    use std::collections::BTreeMap;

    use crate::*;

    /// Fails if a rename rewrites a member, a parameter or a longer name, or forgets to quote.
    #[test]
    fn rename_rewrites_reads_of_the_name_only() {
        let x = [Param { name: "x".into(), ty: Type::Number }];
        assert_eq!(rename("hall.min + hall2.hall * x", "hall", "Main Hall", &[]).as_deref(), Some("`Main Hall`.min + hall2.hall * x"));
        assert_eq!(rename("`Main Hall`[2].max", "Main Hall", "hall", &[]).as_deref(), Some("hall[2].max"));
        assert_eq!(rename("x + y", "x", "z", &x), None);
        assert_eq!(rename("a.hall", "hall", "b", &[]), None);
        assert_eq!(rename("\"hall\"", "hall", "b", &[]), None);
        assert_eq!(rename_member("m.hall[1].min + hall.x", "m", "hall", "Main Hall").as_deref(), Some("m.`Main Hall`[1].min + hall.x"));
        assert_eq!(rename_member("n.hall", "m", "hall", "b"), None);
    }

    fn name(text: &str) -> Member {
        Member::Name(text.into())
    }

    fn point(x: f64, y: f64, z: f64) -> Value {
        Value::tuple(vec![Value::Number(x), Value::Number(y), Value::Number(z)]).unwrap()
    }

    /// `hall` with `min`, `max` and a member named `x`; `Main Hall` with `max`; `route` with nodes 3
    /// and 7; `mirror` with `hall[1].min`; and the plain value `story`.
    fn bindings() -> BTreeMap<String, Bound> {
        let hall = BTreeMap::from([
            (vec![name("min")], point(0.0, 0.0, 0.0)),
            (vec![name("max")], point(4.0, 3.0, 8.0)),
            (vec![name("x")], Value::Number(9.0)),
        ]);
        let route = BTreeMap::from([
            (vec![Member::Index(3)], point(1.0, 0.0, 1.0)),
            (vec![Member::Index(7)], point(2.0, 0.0, 5.0)),
        ]);
        let mirror = BTreeMap::from([(
            vec![name("hall"), Member::Index(1), name("min")],
            point(-4.0, 0.0, 0.0),
        )]);
        BTreeMap::from([
            ("hall".to_string(), Bound::Object(hall)),
            (
                "Main Hall".to_string(),
                Bound::Object(BTreeMap::from([(vec![name("max")], point(1.0, 2.0, 3.0))])),
            ),
            ("route".to_string(), Bound::Object(route)),
            ("mirror".to_string(), Bound::Object(mirror)),
            ("story".to_string(), Bound::Value(Value::Number(4.0))),
        ])
    }

    fn value(source: &str) -> Result<Value, ErrorKind> {
        let inputs = Inputs::default();
        let bindings = bindings();
        Scope::new(&inputs, &bindings)
            .value(source)
            .map_err(|error| error.kind)
    }

    fn checked(source: &str) -> Result<Type, ErrorKind> {
        let inputs = Inputs::default();
        let bindings = bindings();
        check(
            &parse(source).map_err(|e| e.kind)?,
            &[],
            &Scope::new(&inputs, &bindings),
        )
        .map_err(|e| e.kind)
    }

    #[test]
    fn a_member_is_read_by_name_index_and_chain() {
        assert_eq!(value("hall.max"), Ok(point(4.0, 3.0, 8.0)));
        assert_eq!(value("route[7]"), Ok(point(2.0, 0.0, 5.0)));
        assert_eq!(value("mirror.hall[1].min"), Ok(point(-4.0, 0.0, 0.0)));
        assert_eq!(value("`Main Hall`.max"), Ok(point(1.0, 2.0, 3.0)));
        assert_eq!(value("`hall`.max"), Ok(point(4.0, 3.0, 8.0)));
    }

    #[test]
    fn letters_after_the_longest_member_are_component_reads() {
        assert_eq!(value("hall.max.y"), Ok(Value::Number(3.0)));
        assert_eq!(
            value("route[3].xz + (0, story)"),
            Ok(Value::tuple(vec![Value::Number(1.0), Value::Number(5.0)]).unwrap())
        );
        assert_eq!(
            value("hall.x"),
            Ok(Value::Number(9.0)),
            "a member named x wins over a component read"
        );
        assert_eq!(value("mirror.hall[1].min.x"), Ok(Value::Number(-4.0)));
    }

    #[test]
    fn checking_agrees_with_compiling() {
        assert_eq!(checked("hall.max.y"), Ok(Type::Number));
        assert_eq!(checked("route[3]"), Ok(Type::Tuple(Element::Number, 3)));
        assert_eq!(
            checked("hall.nope"),
            Err(ErrorKind::NoMember {
                object: "hall".into(),
                member: ".nope".into()
            })
        );
    }

    #[test]
    fn an_object_is_only_read_for_its_members() {
        assert_eq!(value("hall"), Err(ErrorKind::ObjectAsValue("hall".into())));
        assert_eq!(
            value("hall + 1"),
            Err(ErrorKind::ObjectAsValue("hall".into()))
        );
        assert_eq!(
            value("hall(1)"),
            Err(ErrorKind::ObjectAsValue("hall".into()))
        );
        assert_eq!(
            value("route[4]"),
            Err(ErrorKind::NoMember {
                object: "route".into(),
                member: "[4]".into()
            })
        );
        assert_eq!(
            value("mirror.hall[2].min"),
            Err(ErrorKind::NoMember {
                object: "mirror".into(),
                member: ".hall[2].min".into()
            })
        );
        assert_eq!(
            value("hall.max[0]"),
            Err(ErrorKind::NoMember {
                object: "hall".into(),
                member: ".max[0]".into()
            })
        );
        assert_eq!(
            value("hall.max.q"),
            Err(ErrorKind::NoComponent {
                name: "q".into(),
                len: 3
            })
        );
    }

    #[test]
    fn an_index_is_a_whole_number_literal_on_an_object() {
        assert_eq!(value("story[0]"), Err(ErrorKind::NotAnObject(Type::Number)));
        assert_eq!(
            value("(1, 2)[0]"),
            Err(ErrorKind::NotAnObject(Type::Tuple(Element::Number, 2)))
        );
        assert_eq!(
            parse("route[1.5]").unwrap_err().kind,
            ErrorKind::Expected(Expected::Index)
        );
        assert_eq!(
            parse("route[story]").unwrap_err().kind,
            ErrorKind::Expected(Expected::Index)
        );
        assert_eq!(
            parse("route[3").unwrap_err().kind,
            ErrorKind::Expected(Expected::CloseBracket)
        );
    }

    #[test]
    fn a_reader_of_a_member_reads_the_object() {
        assert_eq!(
            names_read("mirror.hall[1].min.x + `Main Hall`.max.y", &[]),
            ["Main Hall", "mirror"].map(String::from).into()
        );
    }

    #[test]
    fn a_name_is_written_quoted_only_when_it_must_be() {
        assert_eq!(written_name("hall"), "hall");
        assert_eq!(written_name("Main Hall"), "`Main Hall`");
        assert_eq!(written_name("if"), "`if`");
        assert_eq!(written_name("a`b\\c"), r"`a\`b\\c`");
        assert_eq!(
            chain_text(&[
                Member::Name("hall".into()),
                Member::Index(1),
                Member::Name("top left".into())
            ]),
            ".hall[1].`top left`"
        );
        for name in ["Main Hall", "if", "a`b\\c", "spawn (red)"] {
            let source = format!("{}.max", written_name(name));
            assert_eq!(
                names_read(&source, &[]),
                [name.to_string()].into(),
                "{source}"
            );
        }
    }
}

/// A source that gives `values` in turn, and counts what it gave.
fn drawing(src: &str, values: &[f64]) -> (Result<Value, Error>, usize) {
    let mut given = 0;
    let mut source = || {
        let value = values[given % values.len()];
        given += 1;
        value
    };
    let result = evaluate_with(program(src, &Scope::default()).unwrap(), Vec::new(), INPUTS, &mut source);
    (result, given)
}

fn drawn(src: &str, values: &[f64]) -> Value {
    drawing(src, values).0.unwrap()
}

#[test]
fn random_functions_draw_from_the_host() {
    assert_eq!(drawn("random(10)", &[0.25]), Value::Number(2.5));
    assert_eq!(drawn("random(4, 8)", &[0.5]), Value::Number(6.0));
    let last = 1.0 - f64::EPSILON / 2.0;
    assert!(matches!(drawn("random(1, 2)", &[last]), Value::Number(n) if n < 2.0));
    assert_eq!(drawing("random_circle(1)", &[1.5, 0.5]).1, 2);
    let circle = numbers_drawn("random_circle(2)", &[0.25, 0.25]);
    assert!(circle[0].abs() < 1e-12 && (circle[1] - 1.0).abs() < 1e-12, "{circle:?}");
    // u = 1 - e^-0.5 gives a radius of one; a quarter turn puts it all on the second component.
    let u = 1.0 - libm::exp(-0.5);
    assert!(matches!(drawn("random_normal(1)", &[u, 0.0]), Value::Number(n) if (n - 1.0).abs() < 1e-12));
    assert!(matches!(drawn("random_normal(10, 2)", &[u, 0.5]), Value::Number(n) if (n - 8.0).abs() < 1e-12));
    let bump = numbers_drawn("random_normal_2d((1, 1), 3)", &[u, 0.25]);
    assert!((bump[0] - 1.0).abs() < 1e-12 && (bump[1] - 4.0).abs() < 1e-12, "{bump:?}");
    assert_eq!(ty("random_normal_2d(1)"), Type::Tuple(Element::Number, 2));
}

fn numbers_drawn(src: &str, values: &[f64]) -> Vec<f64> {
    drawn(src, values).as_numbers().unwrap()
}

#[test]
fn every_draw_is_taken_whatever_branch_is_kept() {
    let (_, given) = drawing("if true then random(1) else random_circle(1).x", &[0.5]);
    assert_eq!(given, 3);
    assert!(program("random(1) + 1", &Scope::default()).unwrap().draws());
    assert!(!program("1 + 1", &Scope::default()).unwrap().draws());
    let env = Scope::default().define("jitter", &[("x", Type::Number)], "x + random(1)");
    assert!(program("jitter(2)", &env).unwrap().draws());
}

#[test]
fn a_random_function_needs_a_good_source() {
    assert_eq!(error("random(1)", &Scope::default()), ErrorKind::NoRandom);
    assert_eq!(drawing("random(1)", &[1.0]).0.unwrap_err().kind, ErrorKind::BadRandom);
    assert_eq!(drawing("random(1)", &[-0.1]).0.unwrap_err().kind, ErrorKind::BadRandom);
    let count = |expected, found| ErrorKind::ArgCount { expected, found };
    assert_eq!(error("random()", &Scope::default()), count(Arity::Between(1, 2), 0));
    assert_eq!(error("random(1, 2, 3)", &Scope::default()), count(Arity::Between(1, 2), 3));
    assert!(matches!(error("random_circle((1, 2))", &Scope::default()), ErrorKind::WrongType { .. }));
    assert!(matches!(error("random_normal_2d(1, 2)", &Scope::default()), ErrorKind::WrongType { .. }));
}
