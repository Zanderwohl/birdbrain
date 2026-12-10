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
