# The birdbrain language

An expression is a pure function: it has no state, no effects, no loops and no recursion, and every
one finishes. The same inputs give the same output natively and in wasm. The one exception is the
random functions, which take numbers from a sequence the host supplies (see Randomness); given the
same sequence, they too give the same output everywhere.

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

A name in backticks is one name whatever it holds, keywords and spaces included: `` `Main Hall` ``,
`` `if` ``. `` `hall` `` is the same name as `hall`. `written_name` writes a name as an expression
must, quoted only when it is not a valid plain name.

## Objects

A host may bind a name to an **object** (`Bound::Object`, `Env::member`, `Types::member_ty`): a set
of members, each a value, named by a chain of `.name` and `[n]` steps (`Member`). `hall.min`,
`route[3]` and `` mirror.hall[1].`top left` `` read members. `n` is a whole number literal, so what
an index finds is known when the expression is checked; `route[i]` is refused.

A chain resolves the longest run of steps the object has as a member, and letters after it are
component reads: `hall.min.y` is the member `.min`, then its `y`. So a member named `x` wins over
the component read. An object is only read for members: `hall` alone, `hall + 1`, `hall(1)` and a
member it lacks are errors (`ObjectAsValue`, `NoMember`), and `[n]` on a value is `NotAnObject`.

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
unary       = "-" unary | postfix ;               (* binds tighter than ^: -2^2 = 4 *)
postfix     = primary { "." name | "[" digits "]" } ;  (* a component or member: -p.x^2 = (-(p.x))^2 *)

primary     = number
            | text
            | "true" | "false"
            | call
            | name
            | "(" expr ")"
            | "(" expr "," expr { "," expr } ")" ;  (* a tuple; (a) is grouping *)
call        = name "(" [ expr { "," expr } ] ")" ;

name        = name_start { name_char }            (* minus keywords *)
            | "`" { quoted_char | "\`" | "\\" } "`" ;  (* not empty; no line break *)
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
quoted_char = ? any char except '`', '\' and a line break ? ;
```

Whitespace may come between any two tokens. An `if` is not an operand without parentheses:
`1 + (if a then 2 else 3)`. Nesting and the height of the tree are capped at `MAX_DEPTH`, because
the parser, the compiler and `Drop` recurse and the browser's stack is small.

## Types

Three scalar types, Number (`f64`), Text and Bool, and tuples of them. Nothing converts
implicitly; `text(x)` turns any value into text.

A **tuple** is two to four components of one scalar type (`TUPLE_LENGTHS`), written `(1, 2, 3)`:
`(1, true)` and a tuple inside a tuple are errors. Its type is its element type and length
(`Type::Tuple(Element::Number, 3)`). A component is read by letter, `x`, `y`, `z` and `w` for the
first to the fourth; several letters give a tuple of those components, in that order, repeats
allowed: `p.xz`, `p.zyx`, `p.xx`. A point in the plan and the same point in 3D are tuples of two
and three numbers, and `p.xz`, `extend` and `truncate` go between them.

| operator | operands | result |
|---|---|---|
| `-` (unary) | Number, or a tuple of numbers | the same, each component negated |
| `+ -` | Number and Number, or two tuples of numbers of one length | the same, component by component |
| `* /` | Number and Number, or a tuple of numbers and a Number (`*` either way round) | the same, each component scaled |
| `% ^` | Number | Number |
| `+` | Text and Text | Text, joined |
| `< <= > >=` | Number | Bool |
| `== !=` | two of the same type, tuples included | Bool |
| `not and or` | Bool | Bool |
| `if c then a else b` | `c` Bool, `a` and `b` of the same type | that type |

A tuple times a tuple is refused: it could mean the dot product, the cross product or a product
per component, so an expression says which with `dot`, `cross` or its components.

Every expression is checked before it runs, so a run never meets a type it does not expect.

## Library

Angles are radians unless the host declares degrees (`Env::angles` and `Types::angles`, or
`Inputs::with_angles` for the evaluator), which `sin`, `cos`, `tan`, `asin`, `acos`, `atan` and
`atan2` then take and give. In degrees, `sin`, `cos` and `tan` are exact at every multiple of 90°,
so `cos(90)` is 0. `radians` and `degrees` convert as their names say, whichever unit the host uses. `min` and `max` take one argument or more; `random`, `random_normal` and `random_normal_2d` take one
or two; every other
function takes a fixed number. `fract(x)` is `x - floor(x)`, so it lies in [0, 1) for negative `x`
too.

| | functions |
|---|---|
| rounding and sign | `abs sign floor ceil round trunc fract` |
| ranges | `min max clamp(x, lo, hi) lerp(a, b, s) inverse_lerp(a, b, x) smoothstep(a, b, x) step(edge, x)` |
| powers and logs | `sqrt cbrt pow exp ln log2 log10` |
| trigonometry | `sin cos tan asin acos atan atan2(y, x) hypot radians degrees` |
| text | `text(x)` |
| tuples | `extend(t, v)` appends `v`, of `t`'s element type; `truncate(t)` drops the last component |
| tuples of numbers | `length(v) distance(a, b) dot(a, b) normalize(v) cross(a, b)` (three components); `lerp` takes two tuples of one length and a number |
| random (see Randomness) | `random(max)` and `random(min, max)`, uniform in [0, `max`) or [`min`, `max`); `random_circle(radius)`, a point of two numbers uniform in the disk; `random_normal(sd)` and `random_normal(mean, sd)`, normally distributed; `random_normal_2d(sd)` and `random_normal_2d(center, sd)`, a point of two numbers about `(0, 0)` or `center` |

`extend` refuses to make a tuple of five and `truncate` one of one. `normalize` of a zero tuple is
not finite, so it is an error.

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

`Program::scalar_ops` gives a program as ops on numbers alone (`ScalarOp`), for a host that runs it
where a `Run` cannot go, such as a shader. It gives nothing for a program that uses text, a tuple, a
random function or a function Variable. Such a host computes in its own arithmetic, so its results
are only near a `Run`'s.

## Randomness

A random function takes its numbers from the host, through a `Random` given to `Run::step_with` or
`evaluate_with`: each `next` is a number in [0, 1), and anything else is `BadRandom`. A run given
no source (`Run::step`, `evaluate`, or the evaluator's `Store`) fails at the first draw with
`NoRandom`, so a Variable's value can never be random. `Program::draws` says whether a program or
a function it calls draws, so a host knows to give it a source.

The library never makes a number up, so the host decides what the sequence is: a seeded generator
every machine repeats, or one only an authority knows. Draws are taken in the order the program's
ops run, and both branches of an `if` run, so a draw in the branch not kept is still taken. Each
function draws a fixed count (`random` one, the others two), so how many numbers a run takes
depends only on the program.

`random_circle` takes the root of its first draw as the share of the radius, so equal areas are
equally likely. The normal functions use the Box-Muller transform on two draws.

## Determinism

- Every library function goes through `libm`, never `std`'s `f64` methods, which may round
  differently in wasm. `min`, `max` and `clamp` are written as comparisons, since `f64::min` may
  give either zero for `min(-0, 0)`.
- `+ - * / %` and comparison are exact IEEE operations on both platforms, and Rust never fuses a
  multiply and an add on its own.
- Number literals parse through `str::parse`, and `text` formats through `Display`; both are exact
  and the same everywhere.
- `length`, `distance` and `dot` sum their products left to right.
- A result that is NaN or infinite, or a tuple with such a component, is an error, so a NaN's
  payload, which may differ between platforms, never reaches a value or a cache key. Only the
  final value is checked: a NaN in a branch not taken, in a component not read, or in a comparison
  is dropped with it, so `(0/0, 5).y` is 5.
- A run stops past `STEP_LIMIT` ops and joined text past `TEXT_LIMIT` bytes. Function Variables
  that each call the one above twice double the work per Variable, so these bound it. The counts
  are the same on every platform, so the errors are too.

## Dependencies

`reads` walks the parsed tree and reports every name it reads or calls other than the arguments,
an object's name for each member read from it, without evaluating anything; `names_read` does the same from source text. A name in a branch never
taken still counts. The host's inputs and library names are among them. A host checks for an input
with `Reads::contains`, such as whether an expression reads the time. How names resolve to the items
that define them is [evaluation.md](evaluation.md).

`rename` rewrites the reads of one name in source text, so a host can rename an item and keep what
reads it. It works on tokens: a member after a dot and a parameter are left alone, and the new name
is quoted when it needs to be. `rename_member` does the same for one member of one object,
`object.old`.
