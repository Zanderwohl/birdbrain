//! The fixed library of functions and constants. Every one is computed through `libm`, whose
//! results are the same natively and in wasm; `std`'s may round differently between the two.
//! Angles are in radians unless the host declares degrees ([`crate::Angles`]).

use crate::error::ErrorKind;
use crate::value::{Element, TUPLE_LENGTHS, Type, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Builtin {
    Abs,
    Sign,
    Floor,
    Ceil,
    Round,
    Trunc,
    Fract,
    Min,
    Max,
    Clamp,
    Lerp,
    InverseLerp,
    Smoothstep,
    Step,
    Sqrt,
    Cbrt,
    Pow,
    Exp,
    Ln,
    Log2,
    Log10,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Hypot,
    Radians,
    Degrees,
    Text,
    Extend,
    Truncate,
    Length,
    Normalize,
    Distance,
    Dot,
    Cross,
    Random,
    RandomCircle,
    RandomNormal,
    RandomNormal2d,
    /// `sin`, `cos` and `tan` of an angle in degrees. Never named: the compiler puts one in place
    /// of the radian function when its host declares degrees.
    SinDegrees,
    CosDegrees,
    TanDegrees,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arity {
    Exactly(u8),
    AtLeast(u8),
    /// From the first to the second, both included.
    Between(u8, u8),
}

impl Arity {
    pub fn accepts(self, n: usize) -> bool {
        match self {
            Arity::Exactly(k) => n == k as usize,
            Arity::AtLeast(k) => n >= k as usize,
            Arity::Between(lo, hi) => (lo as usize..=hi as usize).contains(&n),
        }
    }
}

/// Named numbers an expression may read. Like a function, a Variable of the same name replaces one.
pub const CONSTANTS: [(&str, f64); 1] = [("pi", std::f64::consts::PI)];

impl Builtin {
    /// Every function an expression can name.
    pub const ALL: [Builtin; 43] = [
        Builtin::Abs,
        Builtin::Sign,
        Builtin::Floor,
        Builtin::Ceil,
        Builtin::Round,
        Builtin::Trunc,
        Builtin::Fract,
        Builtin::Min,
        Builtin::Max,
        Builtin::Clamp,
        Builtin::Lerp,
        Builtin::InverseLerp,
        Builtin::Smoothstep,
        Builtin::Step,
        Builtin::Sqrt,
        Builtin::Cbrt,
        Builtin::Pow,
        Builtin::Exp,
        Builtin::Ln,
        Builtin::Log2,
        Builtin::Log10,
        Builtin::Sin,
        Builtin::Cos,
        Builtin::Tan,
        Builtin::Asin,
        Builtin::Acos,
        Builtin::Atan,
        Builtin::Atan2,
        Builtin::Hypot,
        Builtin::Radians,
        Builtin::Degrees,
        Builtin::Text,
        Builtin::Extend,
        Builtin::Truncate,
        Builtin::Length,
        Builtin::Normalize,
        Builtin::Distance,
        Builtin::Dot,
        Builtin::Cross,
        Builtin::Random,
        Builtin::RandomCircle,
        Builtin::RandomNormal,
        Builtin::RandomNormal2d,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Builtin::Abs => "abs",
            Builtin::Sign => "sign",
            Builtin::Floor => "floor",
            Builtin::Ceil => "ceil",
            Builtin::Round => "round",
            Builtin::Trunc => "trunc",
            Builtin::Fract => "fract",
            Builtin::Min => "min",
            Builtin::Max => "max",
            Builtin::Clamp => "clamp",
            Builtin::Lerp => "lerp",
            Builtin::InverseLerp => "inverse_lerp",
            Builtin::Smoothstep => "smoothstep",
            Builtin::Step => "step",
            Builtin::Sqrt => "sqrt",
            Builtin::Cbrt => "cbrt",
            Builtin::Pow => "pow",
            Builtin::Exp => "exp",
            Builtin::Ln => "ln",
            Builtin::Log2 => "log2",
            Builtin::Log10 => "log10",
            Builtin::Sin | Builtin::SinDegrees => "sin",
            Builtin::Cos | Builtin::CosDegrees => "cos",
            Builtin::Tan | Builtin::TanDegrees => "tan",
            Builtin::Asin => "asin",
            Builtin::Acos => "acos",
            Builtin::Atan => "atan",
            Builtin::Atan2 => "atan2",
            Builtin::Hypot => "hypot",
            Builtin::Radians => "radians",
            Builtin::Degrees => "degrees",
            Builtin::Text => "text",
            Builtin::Extend => "extend",
            Builtin::Truncate => "truncate",
            Builtin::Length => "length",
            Builtin::Normalize => "normalize",
            Builtin::Distance => "distance",
            Builtin::Dot => "dot",
            Builtin::Cross => "cross",
            Builtin::Random => "random",
            Builtin::RandomCircle => "random_circle",
            Builtin::RandomNormal => "random_normal",
            Builtin::RandomNormal2d => "random_normal_2d",
        }
    }

    pub fn named(name: &str) -> Option<Builtin> {
        Builtin::ALL.into_iter().find(|b| b.name() == name)
    }

    pub fn arity(self) -> Arity {
        match self {
            Builtin::Min | Builtin::Max => Arity::AtLeast(1),
            Builtin::Random | Builtin::RandomNormal | Builtin::RandomNormal2d => Arity::Between(1, 2),
            Builtin::Clamp | Builtin::Lerp | Builtin::InverseLerp | Builtin::Smoothstep => {
                Arity::Exactly(3)
            }
            Builtin::Step
            | Builtin::Pow
            | Builtin::Atan2
            | Builtin::Hypot
            | Builtin::Extend
            | Builtin::Distance
            | Builtin::Dot
            | Builtin::Cross => Arity::Exactly(2),
            _ => Arity::Exactly(1),
        }
    }

    /// The type of its result given its arguments' types, which match its arity; or the argument
    /// that does not fit and why.
    pub(crate) fn check(self, args: &[Type]) -> Result<Type, (usize, ErrorKind)> {
        let wrong = |i: usize, expected: Type| {
            let found = args[i];
            (i, ErrorKind::WrongType { expected, found })
        };
        let tuple = |i: usize| match args[i] {
            Type::Tuple(element, len) => Ok((element, len)),
            found => Err((i, ErrorKind::NotATuple(found))),
        };
        let vector = |i: usize| match args[i] {
            Type::Tuple(Element::Number, len) => Ok(len),
            Type::Tuple(_, len) => Err(wrong(i, Type::Tuple(Element::Number, len))),
            found => Err((i, ErrorKind::NotATuple(found))),
        };
        let same = |i: usize, as_: usize| match args[i] == args[as_] {
            true => Ok(()),
            false => Err(wrong(i, args[as_])),
        };
        match self {
            Builtin::Text => Ok(Type::Text),
            Builtin::Lerp => {
                if !args[0].is_numeric() {
                    return Err(wrong(0, Type::Number));
                }
                same(1, 0)?;
                match args[2] {
                    Type::Number => Ok(args[0]),
                    _ => Err(wrong(2, Type::Number)),
                }
            }
            Builtin::Extend => {
                let (element, len) = tuple(0)?;
                if len as usize == *TUPLE_LENGTHS.end() {
                    return Err((0, ErrorKind::TupleLength(len as usize + 1)));
                }
                match args[1] == element.ty() {
                    true => Ok(Type::Tuple(element, len + 1)),
                    false => Err(wrong(1, element.ty())),
                }
            }
            Builtin::Truncate => {
                let (element, len) = tuple(0)?;
                match len as usize == *TUPLE_LENGTHS.start() {
                    true => Err((0, ErrorKind::TupleLength(len as usize - 1))),
                    false => Ok(Type::Tuple(element, len - 1)),
                }
            }
            Builtin::Length => vector(0).map(|_| Type::Number),
            Builtin::Normalize => vector(0).map(|_| args[0]),
            Builtin::Distance | Builtin::Dot => {
                vector(0)?;
                same(1, 0)?;
                Ok(Type::Number)
            }
            Builtin::RandomCircle => match args[0] {
                Type::Number => Ok(Type::Tuple(Element::Number, 2)),
                _ => Err(wrong(0, Type::Number)),
            },
            Builtin::RandomNormal2d => {
                let two = Type::Tuple(Element::Number, 2);
                if args.len() == 2 && args[0] != two {
                    return Err(wrong(0, two));
                }
                match args[args.len() - 1] {
                    Type::Number => Ok(two),
                    _ => Err(wrong(args.len() - 1, Type::Number)),
                }
            }
            Builtin::Cross => {
                let three = Type::Tuple(Element::Number, 3);
                match args.iter().position(|&ty| ty != three) {
                    Some(i) => Err(wrong(i, three)),
                    None => Ok(three),
                }
            }
            _ => match args.iter().position(|&ty| ty != Type::Number) {
                Some(i) => Err(wrong(i, Type::Number)),
                None => Ok(Type::Number),
            },
        }
    }

    /// What to run in its place when angles are in degrees.
    pub(crate) fn in_degrees(self) -> Builtin {
        match self {
            Builtin::Sin => Builtin::SinDegrees,
            Builtin::Cos => Builtin::CosDegrees,
            Builtin::Tan => Builtin::TanDegrees,
            other => other,
        }
    }

    /// Numbers taken from the host's [`crate::Random`] per call; fixed whatever they are.
    pub(crate) fn draws(self) -> usize {
        match self {
            Builtin::Random => 1,
            Builtin::RandomCircle | Builtin::RandomNormal | Builtin::RandomNormal2d => 2,
            _ => 0,
        }
    }

    /// Whether its result is an angle, which the compiler turns into degrees when they are the
    /// host's unit.
    pub(crate) fn gives_an_angle(self) -> bool {
        matches!(
            self,
            Builtin::Asin | Builtin::Acos | Builtin::Atan | Builtin::Atan2
        )
    }
}

/// Applies `b` to `args`, which the checker has matched to its arity and parameter types.
pub(crate) fn apply(b: Builtin, args: &[Value]) -> Value {
    let vector = |i: usize| {
        args[i]
            .as_numbers()
            .unwrap_or_else(|| unreachable!("the checker gives {} tuples of numbers", b.name()))
    };
    let tuple =
        |components: Vec<f64>| Value::Tuple(components.into_iter().map(Value::Number).collect());
    match b {
        Builtin::Text => return Value::Text(text(&args[0])),
        Builtin::Extend => {
            let Value::Tuple(components) = &args[0] else {
                unreachable!()
            };
            let mut components = components.clone();
            components.push(args[1].clone());
            return Value::Tuple(components);
        }
        Builtin::Truncate => {
            let Value::Tuple(components) = &args[0] else {
                unreachable!()
            };
            return Value::Tuple(components[..components.len() - 1].to_vec());
        }
        Builtin::Lerp if matches!(args[0], Value::Tuple(_)) => {
            let (a, c) = (vector(0), vector(1));
            let Value::Number(t) = args[2] else {
                unreachable!()
            };
            return tuple(a.iter().zip(&c).map(|(a, c)| a + (c - a) * t).collect());
        }
        Builtin::Length => return Value::Number(length(&vector(0))),
        Builtin::Normalize => {
            let v = vector(0);
            let l = length(&v);
            return tuple(v.iter().map(|x| x / l).collect());
        }
        Builtin::Distance => {
            let d: Vec<f64> = vector(0)
                .iter()
                .zip(vector(1))
                .map(|(a, c)| c - a)
                .collect();
            return Value::Number(length(&d));
        }
        Builtin::Dot => return Value::Number(dot(&vector(0), &vector(1))),
        Builtin::Cross => {
            let (a, c) = (vector(0), vector(1));
            return tuple(vec![
                a[1] * c[2] - a[2] * c[1],
                a[2] * c[0] - a[0] * c[2],
                a[0] * c[1] - a[1] * c[0],
            ]);
        }
        _ => {}
    }
    let x = |i: usize| match args[i] {
        Value::Number(n) => n,
        _ => unreachable!("the checker gives {} only numbers", b.name()),
    };
    Value::Number(match b {
        Builtin::Abs => libm::fabs(x(0)),
        Builtin::Sign => sign(x(0)),
        Builtin::Floor => libm::floor(x(0)),
        Builtin::Ceil => libm::ceil(x(0)),
        Builtin::Round => libm::round(x(0)),
        Builtin::Trunc => libm::trunc(x(0)),
        Builtin::Fract => x(0) - libm::floor(x(0)),
        Builtin::Min => (1..args.len()).map(x).fold(x(0), min),
        Builtin::Max => (1..args.len()).map(x).fold(x(0), max),
        Builtin::Clamp => clamp(x(0), x(1), x(2)),
        Builtin::Lerp => x(0) + (x(1) - x(0)) * x(2),
        Builtin::InverseLerp => (x(2) - x(0)) / (x(1) - x(0)),
        Builtin::Smoothstep => {
            let s = clamp((x(2) - x(0)) / (x(1) - x(0)), 0.0, 1.0);
            s * s * (3.0 - 2.0 * s)
        }
        Builtin::Step => {
            if x(1) < x(0) {
                0.0
            } else {
                1.0
            }
        }
        Builtin::Sqrt => libm::sqrt(x(0)),
        Builtin::Cbrt => libm::cbrt(x(0)),
        Builtin::Pow => libm::pow(x(0), x(1)),
        Builtin::Exp => libm::exp(x(0)),
        Builtin::Ln => libm::log(x(0)),
        Builtin::Log2 => libm::log2(x(0)),
        Builtin::Log10 => libm::log10(x(0)),
        Builtin::Sin => libm::sin(x(0)),
        Builtin::Cos => libm::cos(x(0)),
        Builtin::Tan => libm::tan(x(0)),
        Builtin::Asin => libm::asin(x(0)),
        Builtin::Acos => libm::acos(x(0)),
        Builtin::Atan => libm::atan(x(0)),
        Builtin::Atan2 => libm::atan2(x(0), x(1)),
        Builtin::Hypot => libm::hypot(x(0), x(1)),
        Builtin::Radians => x(0) / 180.0 * std::f64::consts::PI,
        Builtin::Degrees => x(0) / std::f64::consts::PI * 180.0,
        Builtin::SinDegrees => sin_cos_degrees(x(0)).0,
        Builtin::CosDegrees => sin_cos_degrees(x(0)).1,
        Builtin::TanDegrees => {
            let (sin, cos) = sin_cos_degrees(x(0));
            sin / cos
        }
        _ => unreachable!("{} is applied above", b.name()),
    })
}

/// `draws` holds [`Builtin::draws`] numbers in [0, 1) from the host.
pub(crate) fn apply_random(b: Builtin, args: &[Value], draws: &[f64]) -> Value {
    let x = |i: usize| match args[i] {
        Value::Number(n) => n,
        _ => unreachable!("the checker gives {} a number here", b.name()),
    };
    let pair = |x: f64, y: f64| Value::Tuple(vec![Value::Number(x), Value::Number(y)]);
    // Box-Muller. `1 - u` lies in (0, 1], so the log is finite.
    let normal = || {
        let r = libm::sqrt(-2.0 * libm::log(1.0 - draws[0]));
        let turn = 2.0 * std::f64::consts::PI * draws[1];
        (r * libm::cos(turn), r * libm::sin(turn))
    };
    match b {
        Builtin::Random => match args.len() {
            1 => Value::Number(draws[0] * x(0)),
            _ => {
                // Rounding can carry a draw just under 1 up to `max`, which the range leaves out.
                let (lo, hi) = (x(0), x(1));
                let n = lo + (hi - lo) * draws[0];
                Value::Number(if n == hi && hi != lo { libm::nextafter(hi, lo) } else { n })
            }
        },
        Builtin::RandomCircle => {
            // The root spreads the radius so that equal areas are equally likely.
            let r = libm::sqrt(draws[0]) * x(0);
            let turn = 2.0 * std::f64::consts::PI * draws[1];
            pair(r * libm::cos(turn), r * libm::sin(turn))
        }
        Builtin::RandomNormal => {
            let (mean, sd) = match args.len() {
                1 => (0.0, x(0)),
                _ => (x(0), x(1)),
            };
            Value::Number(mean + sd * normal().0)
        }
        Builtin::RandomNormal2d => {
            let (center, sd) = match args.len() {
                1 => ((0.0, 0.0), x(0)),
                _ => {
                    let c = args[0]
                        .as_numbers()
                        .unwrap_or_else(|| unreachable!("the checker gives a center of two numbers"));
                    ((c[0], c[1]), x(1))
                }
            };
            let (dx, dy) = normal();
            pair(center.0 + sd * dx, center.1 + sd * dy)
        }
        _ => unreachable!("{} draws nothing", b.name()),
    }
}

/// Text as it is, and a tuple's components each by the same rule: `(a, b)`, not `("a", "b")`.
fn text(value: &Value) -> String {
    match value {
        Value::Number(n) => n.to_string(),
        Value::Text(t) => t.clone(),
        Value::Bool(v) => v.to_string(),
        Value::Tuple(components) => {
            let parts: Vec<String> = components.iter().map(text).collect();
            format!("({})", parts.join(", "))
        }
    }
}

/// Summed left to right, the same on every platform.
fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).fold(0.0, |sum, (a, b)| sum + a * b)
}

fn length(v: &[f64]) -> f64 {
    libm::sqrt(dot(v, v))
}

/// Exact at every multiple of 90°, so `cos(90)` is 0 rather than 6e-17 and a turned point lands on
/// round numbers. Elsewhere, the radian functions after reducing to one turn.
fn sin_cos_degrees(degrees: f64) -> (f64, f64) {
    let mut turn = libm::fmod(degrees, 360.0);
    if turn < 0.0 {
        turn += 360.0;
    }
    match turn {
        // A tiny negative angle wraps to exactly 360.
        0.0 | 360.0 => (0.0, 1.0),
        90.0 => (1.0, 0.0),
        180.0 => (0.0, -1.0),
        270.0 => (-1.0, 0.0),
        _ => {
            let radians = turn / 180.0 * std::f64::consts::PI;
            (libm::sin(radians), libm::cos(radians))
        }
    }
}

/// Written out rather than `f64::min`, which may pick either zero for `min(-0, 0)` and lowers
/// differently in wasm.
fn min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

fn max(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

fn clamp(x: f64, lo: f64, hi: f64) -> f64 {
    max(lo, min(x, hi))
}

fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_round_trip() {
        for b in Builtin::ALL {
            assert_eq!(Builtin::named(b.name()), Some(b));
        }
    }

    #[test]
    fn degrees_are_exact_on_the_axes() {
        assert_eq!(sin_cos_degrees(90.0), (1.0, 0.0));
        assert_eq!(sin_cos_degrees(-90.0), (-1.0, 0.0));
        assert_eq!(sin_cos_degrees(540.0), (0.0, -1.0));
        assert_eq!(sin_cos_degrees(0.0), (0.0, 1.0));
        assert_eq!(sin_cos_degrees(-1e-20), (0.0, 1.0));
        let (sin, cos) = sin_cos_degrees(30.0);
        assert!((sin - 0.5).abs() < 1e-15 && (cos - 0.75f64.sqrt()).abs() < 1e-15);
    }
}
