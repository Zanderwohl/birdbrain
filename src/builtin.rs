//! The fixed library of functions and constants. Every one is computed through `libm`, whose
//! results are the same natively and in wasm; `std`'s may round differently between the two.
//! Angles are in radians.

use crate::value::{Type, Value};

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arity {
    Exactly(u8),
    AtLeast(u8),
}

impl Arity {
    pub fn accepts(self, n: usize) -> bool {
        match self {
            Arity::Exactly(k) => n == k as usize,
            Arity::AtLeast(k) => n >= k as usize,
        }
    }
}

/// Named numbers an expression may read. Like a function, a Variable of the same name replaces one.
pub const CONSTANTS: [(&str, f64); 1] = [("pi", std::f64::consts::PI)];

impl Builtin {
    pub const ALL: [Builtin; 32] = [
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
            Builtin::Sin => "sin",
            Builtin::Cos => "cos",
            Builtin::Tan => "tan",
            Builtin::Asin => "asin",
            Builtin::Acos => "acos",
            Builtin::Atan => "atan",
            Builtin::Atan2 => "atan2",
            Builtin::Hypot => "hypot",
            Builtin::Radians => "radians",
            Builtin::Degrees => "degrees",
            Builtin::Text => "text",
        }
    }

    pub fn named(name: &str) -> Option<Builtin> {
        Builtin::ALL.into_iter().find(|b| b.name() == name)
    }

    pub fn arity(self) -> Arity {
        match self {
            Builtin::Min | Builtin::Max => Arity::AtLeast(1),
            Builtin::Clamp | Builtin::Lerp | Builtin::InverseLerp | Builtin::Smoothstep => {
                Arity::Exactly(3)
            }
            Builtin::Step | Builtin::Pow | Builtin::Atan2 | Builtin::Hypot => Arity::Exactly(2),
            _ => Arity::Exactly(1),
        }
    }

    /// None accepts any type.
    pub fn param(self, _index: usize) -> Option<Type> {
        match self {
            Builtin::Text => None,
            _ => Some(Type::Number),
        }
    }

    pub fn result(self) -> Type {
        match self {
            Builtin::Text => Type::Text,
            _ => Type::Number,
        }
    }
}

/// Applies `b` to `args`, which the checker has matched to its arity and parameter types.
pub(crate) fn apply(b: Builtin, args: &[Value]) -> Value {
    if b == Builtin::Text {
        return Value::Text(match &args[0] {
            Value::Number(n) => n.to_string(),
            Value::Text(t) => t.clone(),
            Value::Bool(v) => v.to_string(),
        });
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
        Builtin::Text => unreachable!(),
    })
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
}
