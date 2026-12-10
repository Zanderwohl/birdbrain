# The birdbrain language

An expression is a pure function: it has no state, no effects, no loops and no recursion, and every
one finishes. The same inputs give the same output natively and in wasm.

## Names

An expression reads these names, looked up in this order:

1. the arguments of the function Variable it is the body of
2. the host's inputs: Numbers given to each run by name, such as the time (`Env::input`, or
   `Inputs` for the evaluator)
3. the Variables bound so far, through `Env`
4. the library's functions and its one constant, `pi`

The keywords are reserved: no Variable or argument may take one (`is_valid_name`), and `compile`
refuses an argument named like an input. A host should also refuse its input names for Variables.
A library name is not reserved. A Variable named `sin` or `pi` takes the library's place in every
expression below it, so adding a function to the library later never changes what an existing
expression means.

A function Variable is called with parentheses and is never a value: `f` alone is an error, and so
is calling a value.

## Grammar

```ebnf
expr        = conditional | disjunction ;
conditional = "if" expr "then" expr "else" expr ;

disjunction = conjunction { "or" conjunction } ;
conjunction = negation { "and" negation } ;
negation    = "not" negation | comparison ;
comparison  = sum [ compare_op sum ] ;            (* non-associative: a < b < c is an error *)
compare_op  = "==" | "!=" | "<" | "<=" | ">" | ">=" ;

sum         = product { ( "+" | "-" ) product } ;
product     = power { ( "*" | "/" | "%" ) power } ;
power       = unary [ "^" power ] ;               (* right-associative: 2^3^2 = 2^9 *)
unary       = "-" unary | primary ;               (* binds tighter than ^: -2^2 = 4 *)

primary     = number
            | text
            | "true" | "false"
            | call
            | name
            | "(" expr ")" ;
call        = name "(" [ expr { "," expr } ] ")" ;

name        = name_start { name_char } ;          (* minus keywords *)
name_start  = ? char::is_alphabetic ? | "_" ;
name_char   = ? char::is_alphanumeric ? | "_" ;
keyword     = "if" | "then" | "else" | "and" | "or" | "not" | "true" | "false" ;

number      = digits [ "." digits ] [ exponent ] ;
digits      = digit { [ "_" ] digit } ;           (* 1_000_000; no leading, trailing or doubled _ *)
exponent    = ( "e" | "E" ) [ "+" | "-" ] digit { digit } ;
digit       = "0" … "9" ;

text        = '"' { text_char | escape } '"' ;
text_char   = ? any char except '"' and '\' ? ;
escape      = '\' ( '"' | '\' ) ;
```

Whitespace may come between any two tokens. An `if` is not an operand without parentheses:
`1 + (if a then 2 else 3)`. Nesting and the height of the tree are capped at `MAX_DEPTH`, because
the parser, the compiler and `Drop` recurse and the browser's stack is small.

## Types

Three types: Number (`f64`), Text and Bool. Nothing converts
implicitly; `text(x)` turns any value into text.

| operator | operands | result |
|---|---|---|
| `-` (unary), `+ - * / % ^` | Number | Number |
| `+` | Text and Text | Text, joined |
| `< <= > >=` | Number | Bool |
| `== !=` | two of the same type | Bool |
| `not and or` | Bool | Bool |
| `if c then a else b` | `c` Bool, `a` and `b` of the same type | that type |

Every expression is checked before it runs, so a run never meets a type it does not expect.

## Library

All angles are radians. `min` and `max` take one argument or more; every other function takes a
fixed number. `fract(x)` is `x - floor(x)`, so it lies in [0, 1) for negative `x` too.

| | functions |
|---|---|
| rounding and sign | `abs sign floor ceil round trunc fract` |
| ranges | `min max clamp(x, lo, hi) lerp(a, b, s) inverse_lerp(a, b, x) smoothstep(a, b, x) step(edge, x)` |
| powers and logs | `sqrt cbrt pow exp ln log2 log10` |
| trigonometry | `sin cos tan asin acos atan atan2(y, x) hypot radians degrees` |
| text | `text(x)` |

## Running

`compile` checks the tree against an `Env` and gives a `Program`: postfix ops of four bytes each,
a pool of literals, and the programs of the function Variables it calls. A Variable's value is read
when the expression is compiled and becomes a literal, so a program never reads the host again.
A called function Variable is its own program, holding the values it named as of its own place in
the list.

A host input is a slot, not a literal: `compile` records the highest slot a program and the
functions it calls read (`Program::inputs`), and `Run::new` refuses fewer input values than that.
So a program compiled once can run at any time a host passes in.

A `Run` is a stack machine with no jumps. An `if` computes both branches and keeps one, and
`and` and `or` compute both sides; with no effects, this changes only the time a run takes. A run
owns its stack and programs, so it can be kept and stepped within a budget each frame, and cloned.
`evaluate` runs one to the end.

## Determinism

- Every library function goes through `libm`, never `std`'s `f64` methods, which may round
  differently in wasm. `min`, `max` and `clamp` are written as comparisons, since `f64::min` may
  give either zero for `min(-0, 0)`.
- `+ - * / %` and comparison are exact IEEE operations on both platforms, and Rust never fuses a
  multiply and an add on its own.
- Number literals parse through `str::parse`, and `text` formats through `Display`; both are exact
  and the same everywhere.
- A result that is NaN or infinite is an error, so a NaN's payload, which may differ between
  platforms, never reaches a value or a cache key.
- A run stops past `STEP_LIMIT` ops and joined text past `TEXT_LIMIT` bytes. Function Variables
  that each call the one above twice double the work per Variable, so these bound it. The counts
  are the same on every platform, so the errors are too.

## Dependencies

`reads` walks the parsed tree and reports every name it reads or calls other than the arguments,
without evaluating anything; `names_read` does the same from source text. A name in a branch never
taken still counts. The host's inputs and library names are among them. A host checks for an input
with `Reads::contains`, such as whether an expression reads the time. How names resolve to the items
that define them is [evaluation.md](evaluation.md).
