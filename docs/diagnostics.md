# Diagnostics

Every error and warning from the Vanta 0.2 compiler has a code `Vnnnn`. This
page lists all of them with their meaning, a fix, and a program that
triggers the diagnostic, followed by the exact message the compiler prints
(`--color=never`; `example.va` stands for the file name). Every example on
this page is meant to fail; the first line of each says which code it
produces.

Codes are grouped by the compiler stage that reports them. Numbers that do
not appear (V0240, V0505, V0514) are unused. With `--json`, each diagnostic is
one JSON object; see [cli.md](cli.md#vanta-check).

A diagnostic has a headline, a source excerpt with a label under the
relevant code, and optional `note` and `help` lines. Errors stop the build;
warnings do not. The final summary line (`error: could not compile ...`) is
left out of the examples.

## Index

| Code | Kind | Summary |
|---|---|---|
| [V0001](#v0001) | warning | unused variable |
| [V0002](#v0002) | warning | unreachable statement |
| [V0003](#v0003) | warning | value discarded |
| [V0004](#v0004) | warning | constant condition |
| [V0005](#v0005) | warning | unreachable match arm |
| [V0006](#v0006) | warning | `mut` local never changes |
| [V0100](#v0100) | error | unreadable source |
| [V0101](#v0101) | error | invalid token |
| [V0102](#v0102) | error | syntax error |
| [V0103](#v0103) | error | misplaced `self` |
| [V0104](#v0104) | error | unclosed bracket |
| [V0105](#v0105) | error | integer literal too large |
| [V0201](#v0201) | error | nested optional |
| [V0202](#v0202) | error | wrong generic arguments |
| [V0203](#v0203) | error | invalid composition |
| [V0204](#v0204) | error | incompatible types |
| [V0205](#v0205) | error | infinitely sized type |
| [V0206](#v0206) | error | invalid enum representation |
| [V0207](#v0207) | error | bound not satisfied |
| [V0208](#v0208) | error | method does not match interface |
| [V0209](#v0209) | error | incomplete or extra impl method |
| [V0210](#v0210) | error | duplicate impl |
| [V0211](#v0211) | error | missing return |
| [V0212](#v0212) | error | `init` leaves a field unset |
| [V0213](#v0213) | error | invalid range |
| [V0214](#v0214) | error | generic function as value |
| [V0215](#v0215) | error | variant needs arguments |
| [V0216](#v0216) | error | wrong number of indexes |
| [V0217](#v0217) | error | not indexable |
| [V0218](#v0218) | error | invalid unary operator |
| [V0219](#v0219) | error | `??` without optional |
| [V0220](#v0220) | error | string concatenation unavailable |
| [V0221](#v0221) | error | operator not defined |
| [V0222](#v0222) | error | invalid conversion |
| [V0223](#v0223) | error | invalid array literal |
| [V0224](#v0224) | error | invalid statement in `defer` |
| [V0225](#v0225) | error | invalid `fail` or `try` |
| [V0226](#v0226) | error | cannot infer `none` or `null` |
| [V0227](#v0227) | error | literal out of range |
| [V0228](#v0228) | error | not callable |
| [V0229](#v0229) | error | wrong number of arguments |
| [V0230](#v0230) | error | method/static confusion |
| [V0231](#v0231) | error | enum used as constructor |
| [V0232](#v0232) | error | cannot infer generic argument |
| [V0233](#v0233) | error | composite needs named fields |
| [V0234](#v0234) | error | field set twice |
| [V0235](#v0235) | error | missing field value |
| [V0236](#v0236) | error | unknown method |
| [V0237](#v0237) | error | consuming method through `dyn` |
| [V0238](#v0238) | error | invalid named argument |
| [V0239](#v0239) | error | ignored error result |
| [V0241](#v0241) | error | no value |
| [V0242](#v0242) | error | misplaced `yield` |
| [V0243](#v0243) | error | `break` outside a loop |
| [V0244](#v0244) | error | non-integer range |
| [V0245](#v0245) | error | not iterable |
| [V0246](#v0246) | error | invalid range pattern |
| [V0247](#v0247) | error | `none` pattern on non-optional |
| [V0248](#v0248) | error | wrong pattern arity |
| [V0249](#v0249) | error | unknown variant in pattern |
| [V0250](#v0250) | error | binding in alternative pattern |
| [V0251](#v0251) | error | match arm block without `yield` |
| [V0252](#v0252) | error | non-exhaustive match |
| [V0301](#v0301) | error | view stored where it cannot be tracked |
| [V0302](#v0302) | error | view outlives its source |
| [V0303](#v0303) | error | cannot copy owning elements |
| [V0304](#v0304) | error | `ref` of a temporary |
| [V0305](#v0305) | error | move out of a place |
| [V0306](#v0306) | error | `mut` argument is not a place |
| [V0307](#v0307) | error | overlapping `mut` argument |
| [V0308](#v0308) | error | write to read-only value |
| [V0309](#v0309) | error | use while borrowed |
| [V0310](#v0310) | error | assignment to constant |
| [V0311](#v0311) | error | assignment to a non-variable name |
| [V0312](#v0312) | error | invalid assignment target |
| [V0313](#v0313) | error | invalid `each ref` |
| [V0314](#v0314) | error | invalid `claim` target |
| [V0315](#v0315) | error | use after move |
| [V0316](#v0316) | error | move inside `defer` |
| [V0317](#v0317) | error | use before assignment |
| [V0401](#v0401) | error | invalid compile-time condition |
| [V0402](#v0402) | error | not a constant expression |
| [V0403](#v0403) | error | not evaluable at compile time |
| [V0404](#v0404) | error | static assertion failed |
| [V0405](#v0405) | error | type requirement violated |
| [V0406](#v0406) | error | division by zero in a constant |
| [V0407](#v0407) | error | non-assertion in `compile` block |
| [V0500](#v0500) | error | cannot read source file |
| [V0501](#v0501) | error | module not found |
| [V0502](#v0502) | error | invalid or missing `main` |
| [V0503](#v0503) | error | built-in type name reused |
| [V0504](#v0504) | error | duplicate declaration |
| [V0506](#v0506) | error | not visible |
| [V0507](#v0507) | error | no such item in module |
| [V0508](#v0508) | error | `Self` outside a type |
| [V0509](#v0509) | error | expected a type |
| [V0510](#v0510) | error | unknown type |
| [V0511](#v0511) | error | recursive alias |
| [V0512](#v0512) | error | not an interface |
| [V0513](#v0513) | error | misplaced `self` or manual marker impl |
| [V0515](#v0515) | error | type used as a value |
| [V0516](#v0516) | error | unknown name |
| [V0517](#v0517) | error | unknown associated item |
| [V0518](#v0518) | error | unknown field |
| [V0519](#v0519) | error | ambiguous promoted field |
| [V0520](#v0520) | error | property access not allowed |
| [V0601](#v0601) | error | invalid tactic argument |
| [V0602](#v0602) | error | unknown tactic |
| [V0603](#v0603) | error | tactic does not apply |
| [V0604](#v0604) | error | conflicting tactics |
| [V0605](#v0605) | error | leaving a region |
| [V0606](#v0606) | error | `parallel` on a loop |
| [V0607](#v0607) | warning | `simd` on `while` |
| [V0608](#v0608) | error | region output mismatch |
| [V0609](#v0609) | error | tactic needs a loop |
| [V0610](#v0610) | error | invalid reduction |
| [V0611](#v0611) | error | region cannot run in parallel |
| [V0612](#v0612) | warning | `fuse` not implemented |
| [V0613](#v0613) | error | region writes outer local |
| [V0701](#v0701) | error | threads in freestanding build |
| [V0702](#v0702) | error | invalid `spawn` |
| [V0703](#v0703) | error | unsafe task argument |
| [V0704](#v0704) | error | invalid `await` or `task` |
| [V0705](#v0705) | error | task dropped immediately |
| [V0801](#v0801) | error | invalid extern or export function |
| [V0802](#v0802) | error | global variable needs `unsafe` |
| [V0803](#v0803) | error | raw memory operation needs `unsafe` |
| [V0804](#v0804) | error | call needs `unsafe` |
| [V0901](#v0901) | error | C compiler rejected generated code |

## Warnings

### V0001

**unused variable** (warning). A local variable is assigned but never read.

Fix: Remove it, or start its name with `_`.

<!-- warns -->
```vanta
// warning[V0001] (intentional)
func main() -> i32 [
    count = 5
    return 0
]
```

```text
warning[V0001]: unused variable `count`
 --> example.va:3:5
  |
3 |     count = 5
  |     ^^^^^ never read
  |
  = help: remove it, or name it `_count` if that is intentional
```

### V0002

**unreachable statement** (warning). A statement follows `return`, `break`, `continue`, `fail` or a call that never returns.

Fix: Remove the statement or the early exit.

<!-- warns -->
```vanta
// warning[V0002] (intentional)
func f() -> i32 [
    return 1
    panic("never")
]
```

```text
warning[V0002]: unreachable statement
 --> example.va:4:5
  |
4 |     panic("never")
  |     ^^^^^^^^^^^^^^ never runs
  |
  = help: remove it, or move it before the `return`/`break`
```

### V0003

**value discarded** (warning). An expression statement computes a value that is not used.

Fix: Assign the value or remove the statement.

<!-- warns -->
```vanta
// warning[V0003] (intentional)
func main() -> i32 [
    mut x = 1
    x + 1
    x = 2
    return 0
]
```

```text
warning[V0003]: this value is computed and then discarded
 --> example.va:4:5
  |
4 |     x + 1
  |     ^^^^^ unused value
```

### V0004

**constant condition** (warning). A `when` or `while` condition is a constant.

Fix: Remove the condition or the dead branch; use `compile when` for build-time choices.

<!-- warns -->
```vanta
// warning[V0004] (intentional)
func main() -> i32 [
    when (1 > 2) [
        panic("no")
    ]
    return 0
]
```

```text
warning[V0004]: condition is always `false`
 --> example.va:3:11
  |
3 |     when (1 > 2) [
  |           ^^^^^ constant condition
```

### V0005

**unreachable match arm** (warning). An earlier arm already matches every value.

Fix: Remove the arm or move it before the catch-all.

<!-- warns -->
```vanta
// warning[V0005] (intentional)
func f(n: i32) -> i32 = match n [
    _: 0
    1: 1
]
```

```text
warning[V0005]: unreachable match arm
 --> example.va:4:5
  |
4 |     1: 1
  |     ^^^^ an earlier arm matches everything
```

### V0006

**`mut` local never changes** (warning). A local is declared with `mut`, but nothing assigns or changes it.

Fix: Remove `mut`.

<!-- warns -->
```vanta
// warning[V0006] (intentional)
func main() -> i32 [
    mut limit = 10
    return limit
]
```

```text
warning[V0006]: `limit` is declared `mut` but never changes
 --> example.va:3:9
  |
3 |     mut limit = 10
  |         ^^^^^ never changed
  |
  = help: remove `mut`: `limit = ...`
```

## Lexer and parser

### V0100

**unreadable source** (error). The source file is not valid UTF-8, or is larger than the limit.

Fix: Save the file as UTF-8.

Produced for a file containing the byte `0xE9` (Latin-1 `é`) in a string literal:

```text
error[V0100]: /home/user/example.va is not valid UTF-8
```

### V0101

**invalid token** (error). The lexer found a character or literal it cannot read: an unknown character, an unterminated string, a bad escape, letters after a number.

Fix: Fix the literal; numbers have no suffixes (`x: u8 = 10`, not `10u8`).

<!-- fails -->
```vanta
// error[V0101] (intentional)
func main() -> i32 [
    x = 10u8
    return 0
]
```

```text
error[V0101]: unexpected letter after number literal
 --> example.va:3:11
  |
3 |     x = 10u8
  |           ^ literals take their type from context; use `as` to convert
```

### V0102

**syntax error** (error). The parser expected something else here. The message says what was expected.

Fix: Follow the message; common causes are `let`, missing parentheses around a `when` condition, and chained comparisons.

<!-- fails -->
```vanta
// error[V0102] (intentional)
func main() -> i32 [
    x = 3
    when x > 2 [
        x = 1
    ]
    return 0
]
```

```text
error[V0102]: expected `(` around the condition, found `x`
 --> example.va:4:10
  |
4 |     when x > 2 [
  |          ^ expected `(` around the condition
  |
  = help: conditions are written in parentheses: `when (x > 0) [ ... ]`
```

### V0103

**misplaced `self`** (error). `self` is used outside a method or is not the first parameter.

Fix: Make `self` the first parameter of a method.

<!-- fails -->
```vanta
// error[V0103] (intentional)
type P [
    x: i32
    func get(n: i32, self) -> i32 = x
]
```

```text
error[V0103]: `self` must be the first parameter
 --> example.va:4:22
  |
4 |     func get(n: i32, self) -> i32 = x
  |                      ^^^^ move `self` first
```

### V0104

**unclosed bracket** (error). A block, array or `match` is not closed before the end of the file.

Fix: Add the missing `]`.

<!-- fails -->
```vanta
// error[V0104] (intentional)
func main() -> i32 [
    return 0
```

```text
error[V0104]: unclosed block
 --> example.va:2:20
  |
2 | func main() -> i32 [
  |                    ^ this `[` is never closed
  |
  = help: add `]` to close the block
```

### V0105

**integer literal too large** (error). The literal does not fit in 64 bits.

Fix: Use a smaller value or a float.

<!-- fails -->
```vanta
// error[V0105] (intentional)
func main() -> i32 [
    x = 99999999999999999999
    return 0
]
```

```text
error[V0105]: integer literal is too large
 --> example.va:3:9
  |
3 |     x = 99999999999999999999
  |         ^^^^^^^^^^^^^^^^^^^^ does not fit in 64 bits
```

## Types and expressions

### V0201

**nested optional** (error). `T??` is not allowed.

Fix: Use one level of optional, or an enum.

<!-- fails -->
```vanta
// error[V0201] (intentional)
alias Maybe = i32?

func main() -> i32 [
    x: Maybe? = none
    return 0
]
```

```text
error[V0201]: nested optional types are not allowed
 --> example.va:5:8
  |
5 |     x: Maybe? = none
  |        ^^^^^^ `T??`
  |
  = help: use a single `T?`, or an enum to distinguish the cases
```

### V0202

**wrong generic arguments** (error). A generic type or function got the wrong number or kind of generic arguments, or an array length is not constant.

Fix: Give the arguments the declaration expects.

<!-- fails -->
```vanta
// error[V0202] (intentional)
type Box[T] [
    v: T
]

func f(b: Box) [
]
```

```text
error[V0202]: `Box` needs 1 generic argument(s)
 --> example.va:6:11
  |
6 | func f(b: Box) [
  |           ^^^ missing generic arguments
  |
  = help: write `Box[...]`
```

### V0203

**invalid composition** (error). A `with` component is not a structure, or a type is composed with itself.

Fix: Compose only structure types.

<!-- fails -->
```vanta
// error[V0203] (intentional)
type A with i32 [
    x: i32
]
```

```text
error[V0203]: `i32` cannot be used with `with`
 --> example.va:2:13
  |
2 | type A with i32 [
  |             ^^^ only structure types can be composed
```

### V0204

**incompatible types** (error). A value has a different type than expected, and no implicit conversion applies.

Fix: Convert explicitly with `as`, or change the declared type.

<!-- fails -->
```vanta
// error[V0204] (intentional)
func main() -> i32 [
    x: i32 = 1.5
    return 0
]
```

```text
error[V0204]: incompatible types
 --> example.va:3:14
  |
3 |     x: i32 = 1.5
  |              ^^^ expected i32, found float literal
  |
  = help: convert explicitly: `value as i32`
```

### V0205

**infinitely sized type** (error). A structure or enum contains itself directly.

Fix: Store a pointer, or a collection such as `List[T]`.

<!-- fails -->
```vanta
// error[V0205] (intentional)
type Node [
    next: Node
]
```

```text
error[V0205]: type `Node` contains itself and would have infinite size
 --> example.va:2:6
  |
2 | type Node [
  |      ^^^^ recursive type
  |
  = help: store the recursive part behind a pointer, e.g. in a `List[T]` or `Box[T]`
```

### V0206

**invalid enum representation** (error). The representation type is not an integer, an enum with payloads chooses one, or a variant value does not fit or repeats.

Fix: Use an integer type and distinct values that fit.

<!-- fails -->
```vanta
// error[V0206] (intentional)
enum Small: u8 [
    A = 1
    B = 300
]
```

```text
error[V0206]: variant value 300 does not fit in `u8`
 --> example.va:4:5
  |
4 |     B = 300
  |     ^ out of range
```

### V0207

**bound not satisfied** (error). A generic argument does not implement an interface required by the parameter's bound.

Fix: Implement the interface for the type, or use another type.

<!-- fails -->
```vanta
// error[V0207] (intentional)
interface Named [
    func name() -> str
]

func show[T: Named](x: T) [
]

func main() -> i32 [
    show(5)
    return 0
]
```

```text
error[V0207]: `i32` does not implement `Named`
  --> example.va:10:5
   |
10 |     show(5)
   |     ^^^^^^^ required by `T: Named` in `show`
   |
   = help: add `impl Named for i32 [ ... ]`
```

### V0208

**method does not match interface** (error). An `impl` method's signature differs from the interface's.

Fix: Copy the signature from the interface.

<!-- fails -->
```vanta
// error[V0208] (intentional)
interface Area [
    func area() -> f64
]

type Sq [
    s: f64
]

impl Area for Sq [
    func area() -> i32 = 1
]
```

```text
error[V0208]: method `area` does not match its declaration in `Area`
  --> example.va:11:5
   |
 3 |     func area() -> f64
   |     ------------------ declared here
...
11 |     func area() -> i32 = 1
   |     ^^^^^^^^^^^^^^^^^^^^^^ signature mismatch
```

### V0209

**incomplete or extra impl method** (error). An `impl` misses a method without a default, or defines a method the interface does not have.

Fix: Implement exactly the interface's methods.

<!-- fails -->
```vanta
// error[V0209] (intentional)
interface Area [
    func area() -> f64
]

type Sq [
    s: f64
]

impl Area for Sq [
]
```

```text
error[V0209]: `impl Area for Sq` is missing method `area`
  --> example.va:10:1
   |
10 | impl Area for Sq [
   | ^^^^^^^^^^^^^^^^^^ incomplete implementation
```

### V0210

**duplicate impl** (error). The same interface is implemented twice for a type.

Fix: Remove one implementation.

<!-- fails -->
```vanta
// error[V0210] (intentional)
interface Named [
    func name() -> str
]

type T [
    x: i32
]

impl Named for T [
    func name() -> str = "a"
]

impl Named for T [
    func name() -> str = "b"
]
```

```text
error[V0210]: `Named` is implemented twice for `T`
  --> example.va:14:1
   |
14 | impl Named for T [
   | ^^^^^^^^^^^^^^^^^^ duplicate implementation
```

### V0211

**missing return** (error). A function with a return type can reach its end without returning.

Fix: Return a value on every path, or end with `panic(...)`.

<!-- fails -->
```vanta
// error[V0211] (intentional)
func sign(x: i32) -> i32 [
    when (x > 0) [ return 1 ]
]
```

```text
error[V0211]: function `sign` can reach its end without returning a `i32`
 --> example.va:4:1
  |
4 | ]
  | ^ missing `return`
  |
  = help: add a `return` statement on every path
```

### V0212

**`init` leaves a field unset** (error). A field without a default is not assigned in `init`.

Fix: Assign the field in `init` or give it a default.

<!-- fails -->
```vanta
// error[V0212] (intentional)
type P [
    name: String

    init(n: i32) [
    ]
]
```

```text
error[V0212]: `init` does not initialize field `name`
 --> example.va:5:5
  |
3 |     name: String
  |     ---- declared here without a default
...
5 |     init(n: i32) [
  |     ^^^^^^^^^^^^^^ field left uninitialized
  |
  = help: assign `self.name = ...` in `init`, or give the field a default value
```

### V0213

**invalid range** (error). A range is used outside `each`, slicing or patterns, or a loop range lacks a bound.

Fix: Use ranges only in those places, with both bounds in loops.

<!-- fails -->
```vanta
// error[V0213] (intentional)
func main() -> i32 [
    r = 1..5
    return 0
]
```

```text
error[V0213]: a range is only valid in `each`, slicing and patterns
 --> example.va:3:9
  |
3 |     r = 1..5
  |         ^^^^ range here
  |
  = help: iterate with `each i in 0..n [ ... ]` or slice with `xs[a..b]`
```

### V0214

**generic function as value** (error). A generic function is used as a function value without generic arguments.

Fix: Give the arguments: `f[i32]`.

<!-- fails -->
```vanta
// error[V0214] (intentional)
func id[T](own x: T) -> T = x

func main() -> i32 [
    f = id
    return 0
]
```

```text
error[V0214]: generic function `id` needs explicit type arguments to be used as a value
 --> example.va:5:9
  |
5 |     f = id
  |         ^^ generic function
```

### V0215

**variant needs arguments** (error). A variant with fields is used without arguments.

Fix: Construct it with its fields: `Shape.Circle(1.0)`.

<!-- fails -->
```vanta
// error[V0215] (intentional)
enum Shape [
    Circle(f64)
]

func main() -> i32 [
    s = Shape.Circle
    return 0
]
```

```text
error[V0215]: variant `Circle` has fields; construct it with arguments
 --> example.va:7:9
  |
7 |     s = Shape.Circle
  |         ^^^^^^^^^^^^ missing arguments
```

### V0216

**wrong number of indexes** (error). Indexing takes one index; some built-ins need exactly one type argument.

Fix: Use one index: `grid[i][j]`.

<!-- fails -->
```vanta
// error[V0216] (intentional)
func main() -> i32 [
    xs = [1, 2, 3]
    y = xs[0, 1]
    return 0
]
```

```text
error[V0216]: indexing takes exactly one index
 --> example.va:4:9
  |
4 |     y = xs[0, 1]
  |         ^^^^^^^^ wrong number of indices
```

### V0217

**not indexable** (error). The value cannot be indexed or sliced.

Fix: Index arrays, spans, strings (slicing), pointers or types implementing `Index[T]`.

<!-- fails -->
```vanta
// error[V0217] (intentional)
func main() -> i32 [
    x = 5
    y = x[0]
    return 0
]
```

```text
error[V0217]: `i32` cannot be indexed
 --> example.va:4:9
  |
4 |     y = x[0]
  |         ^^^^ not indexable
```

### V0218

**invalid unary operator** (error). `-` or `~` is applied to a type that does not support it.

Fix: Use `-` on signed numbers and `~` on integers.

<!-- fails -->
```vanta
// error[V0218] (intentional)
func main() -> i32 [
    x = -true
    return 0
]
```

```text
error[V0218]: cannot negate a value of type `bool`
 --> example.va:3:9
  |
3 |     x = -true
  |         ^^^^^ negation needs a signed number
```

### V0219

**`??` without optional** (error). The left side of `??` is not optional.

Fix: Remove `??`, or make the left side optional.

<!-- fails -->
```vanta
// error[V0219] (intentional)
func main() -> i32 [
    x = 5
    y = x ?? 0
    return 0
]
```

```text
error[V0219]: `??` needs an optional value on the left, found `i32`
 --> example.va:4:9
  |
4 |     y = x ?? 0
  |         ^ not optional
```

### V0220

**string concatenation unavailable** (error). `+` on strings needs `String`, which allocates; it is not available in freestanding builds.

Fix: Build the string in a caller-provided buffer.

Built with `vanta build --target freestanding example.va`:

<!-- skip -->
```vanta
export "f" func f() -> usize [
    s = "a" + "b"  // error[V0220] in freestanding builds
    return s.len()
]
```

```text
error[V0220]: string concatenation allocates and is unavailable in freestanding builds
 --> example.va:2:9
  |
2 |     s = "a" + "b"
  |         ^^^^^^^^^ allocates
```

### V0221

**operator not defined** (error). The operator is not defined for this type (for example arithmetic on `bool`, `==` on structures, `+=` on strings).

Fix: Use a method or compare fields; for strings use `push`.

<!-- fails -->
```vanta
// error[V0221] (intentional)
func main() -> i32 [
    mut s = String.from("a")
    s += "b"
    return 0
]
```

```text
error[V0221]: `+=` is not defined for `String`
 --> example.va:4:5
  |
4 |     s += "b"
  |     ^^^^^^^^ unsupported operator
  |
  = help: append with `text.push(other)` on a `String`
```

### V0222

**invalid conversion** (error). `as` cannot convert between these types.

Fix: See the conversion table in types.md; some conversions need a library function such as `strings.parse_int`.

<!-- fails -->
```vanta
// error[V0222] (intentional)
func main() -> i32 [
    x = "12" as i32
    return 0
]
```

```text
error[V0222]: cannot convert `str` to `i32` with `as`
 --> example.va:3:9
  |
3 |     x = "12" as i32
  |         ^^^^^^^^^^^ invalid conversion
  |
  = help: use `strings.from(value)` or `strings.parse_int(text)`
```

### V0223

**invalid array literal** (error). An array literal has the wrong length, or the target type cannot be built from one.

Fix: Give exactly N elements, or use a constructor.

<!-- fails -->
```vanta
// error[V0223] (intentional)
func main() -> i32 [
    xs: i32[3] = [1, 2]
    return 0
]
```

```text
error[V0223]: expected an array of 3 elements, found 2
 --> example.va:3:18
  |
3 |     xs: i32[3] = [1, 2]
  |                  ^^^^^^ wrong length

error[V0204]: incompatible types
 --> example.va:3:18
  |
3 |     xs: i32[3] = [1, 2]
  |                  ^^^^^^ expected i32[3], found i32[2]
```

### V0224

**invalid statement in `defer`** (error). `defer` cannot contain `return`, `yield`, `break`, `continue` or `try`.

Fix: Move the control flow out of the deferred code.

<!-- fails -->
```vanta
// error[V0224] (intentional)
func f() -> i32 [
    defer [
        return 1
    ]
    return 0
]
```

```text
error[V0224]: `return` cannot be used inside `defer`
 --> example.va:4:9
  |
4 |         return 1
  |         ^^^^^^^^ inside defer
```

### V0225

**invalid `fail` or `try`** (error). `fail` or `try` is used in a function without a matching error or optional return type, or the error types differ.

Fix: Declare `-> T ! E` (or `-> T?` for optionals) with the same error type.

<!-- fails -->
```vanta
// error[V0225] (intentional)
func f() -> i32 [
    fail "oops"
]
```

```text
error[V0225]: `fail` needs the function to declare an error type
 --> example.va:3:5
  |
3 |     fail "oops"
  |     ^^^^^^^^^^^ function cannot fail
  |
  = help: declare it: `-> T ! ErrorType`

error[V0211]: function `f` can reach its end without returning a `i32`
 --> example.va:4:1
  |
4 | ]
  | ^ missing `return`
  |
  = help: add a `return` statement on every path
```

### V0226

**cannot infer `none` or `null`** (error). `none` or `null` has no type context.

Fix: Annotate the variable: `x: i32? = none`.

<!-- fails -->
```vanta
// error[V0226] (intentional)
func main() -> i32 [
    x = none
    return 0
]
```

```text
error[V0226]: cannot infer the type of `none`
 --> example.va:3:9
  |
3 |     x = none
  |         ^^^^ unknown optional type
  |
  = help: annotate the variable: `value: i32? = none`
```

### V0227

**literal out of range** (error). A literal does not fit in the expected type.

Fix: Use a value in range or a wider type.

<!-- fails -->
```vanta
// error[V0227] (intentional)
func main() -> i32 [
    x: i8 = 200
    return 0
]
```

```text
error[V0227]: literal 200 does not fit in `i8`
 --> example.va:3:13
  |
3 |     x: i8 = 200
  |             ^^^ range is -128..=127
```

### V0228

**not callable** (error). The expression is not a function.

Fix: Call functions, methods or constructors only.

<!-- fails -->
```vanta
// error[V0228] (intentional)
func main() -> i32 [
    x = 5
    y = x(1)
    return 0
]
```

```text
error[V0228]: `i32` is not callable
 --> example.va:4:9
  |
4 |     y = x(1)
  |         ^ not a function
```

### V0229

**wrong number of arguments** (error). A call or construction has too many or too few arguments.

Fix: Match the parameter list.

<!-- fails -->
```vanta
// error[V0229] (intentional)
func add(a: i32, b: i32) -> i32 = a + b

func main() -> i32 [
    return add(1)
]
```

```text
error[V0229]: missing argument `b` for `add`
 --> example.va:5:12
  |
5 |     return add(1)
  |            ^^^^^^ expected `b: i32`
```

### V0230

**method/static confusion** (error). A method is called on a type, or a static function on a value.

Fix: Call methods on values and static functions on the type.

<!-- fails -->
```vanta
// error[V0230] (intentional)
type P [
    x: i32
    func get() -> i32 = x
]

func main() -> i32 [
    return P.get()
]
```

```text
error[V0230]: `get` is a method; call it on a value: `value.get(...)`
 --> example.va:8:14
  |
8 |     return P.get()
  |              ^^^ needs a receiver
```

### V0231

**enum used as constructor** (error). An enum is called like a function.

Fix: Construct a variant: `Color.Red`.

<!-- fails -->
```vanta
// error[V0231] (intentional)
enum Color [
    Red
]

func main() -> i32 [
    c = Color()
    return 0
]
```

```text
error[V0231]: enum `Color` is constructed through a variant: `Color.Variant`
 --> example.va:7:9
  |
7 |     c = Color()
  |         ^^^^^^^ not a structure
```

### V0232

**cannot infer generic argument** (error). A generic parameter does not appear in the arguments.

Fix: Give the argument explicitly: `make[i32]()`.

<!-- fails -->
```vanta
// error[V0232] (intentional)
func make[T]() -> i32 = 0

func main() -> i32 [
    return make()
]
```

```text
error[V0232]: cannot infer generic parameter `T` of `make`
 --> example.va:5:12
  |
5 |     return make()
  |            ^^^^^^ add explicit type arguments
  |
  = help: write `make[...](...)`
```

### V0233

**composite needs named fields** (error). A composite type (`type T = A with B`) is constructed positionally.

Fix: Name the components: `T(A: ..., B: ...)`.

<!-- fails -->
```vanta
// error[V0233] (intentional)
type A [
    x: i32 = 0
]

type B [
    y: i32 = 0
]

type C = A with B

func main() -> i32 [
    c = C(A(), B())
    return 0
]
```

```text
error[V0233]: a composite type is built with named fields
  --> example.va:13:9
   |
13 |     c = C(A(), B())
   |         ^^^^^^^^^^^ positional arguments
   |
   = help: name each value: `Rigidbody(mass: 1.0)`
```

### V0234

**field set twice** (error). A construction names the same field twice.

Fix: Remove the duplicate.

<!-- fails -->
```vanta
// error[V0234] (intentional)
type P [
    x: i32
]

func main() -> i32 [
    p = P(x: 1, x: 2)
    return 0
]
```

```text
error[V0234]: field `x` is set twice
 --> example.va:7:20
  |
7 |     p = P(x: 1, x: 2)
  |                    ^ duplicate
```

### V0235

**missing field value** (error). A field has no default and its type has no zero value (for example a function type or `dyn`).

Fix: Give the field a value.

<!-- fails -->
```vanta
// error[V0235] (intentional)
type Handler [
    run: func(i32) -> i32
]

func main() -> i32 [
    h = Handler()
    return 0
]
```

```text
error[V0235]: field `run` of type `func(i32) -> i32` must be given a value
 --> example.va:7:9
  |
7 |     h = Handler()
  |         ^^^^^^^^^ missing field
  |
  = help: this type has no zero value
```

### V0236

**unknown method** (error). The type has no method of this name.

Fix: Check the name; see stdlib.md for library types.

<!-- fails -->
```vanta
// error[V0236] (intentional)
func main() -> i32 [
    s = "abc"
    n = s.size()
    return 0
]
```

```text
error[V0236]: `str` has no method `size`
 --> example.va:4:11
  |
4 |     n = s.size()
  |           ^^^^ unknown method
```

### V0237

**consuming method through `dyn`** (error). A method taking `own self` cannot be called on `dyn[I]`.

Fix: Call it on the concrete type, or make the method borrow `self`.

<!-- fails -->
```vanta
// error[V0237] (intentional)
interface Closer [
    func close(own self)
]

func shut(c: dyn[Closer]) [
    c.close()
]
```

```text
error[V0237]: consuming methods cannot be called through `dyn`
 --> example.va:7:7
  |
7 |     c.close()
  |       ^^^^^ consumes self
```

### V0238

**invalid named argument** (error). A named argument does not exist, is repeated, or comes before a positional one.

Fix: Use the parameter names, each once, after positional arguments.

<!-- fails -->
```vanta
// error[V0238] (intentional)
func area(w: f64, h: f64) -> f64 = w * h

func main() -> i32 [
    a = area(w: 1.0, height: 2.0)
    return 0
]
```

```text
error[V0238]: `area` has no parameter `height`
 --> example.va:5:22
  |
5 |     a = area(w: 1.0, height: 2.0)
  |                      ^^^^^^ unknown parameter
```

### V0239

**ignored error result** (error). A call to a function that can fail is used as a statement, so its error would be lost.

Fix: Handle it with `try`, `match` or `.unwrap()`, or check `.is_ok()`.

<!-- fails -->
```vanta
// error[V0239] (intentional)
func save() -> void ! str [
    fail "disk full"
]

func main() -> i32 [
    save()
    return 0
]
```

```text
error[V0239]: the error result of this call is ignored
 --> example.va:7:5
  |
7 |     save()
  |     ^^^^^^ unhandled error
  |
  = help: propagate it with `try`, or handle it with `match`
```

### V0241

**no value** (error). A `void` expression is used as a value.

Fix: Do not assign the result of a function that returns nothing.

<!-- fails -->
```vanta
// error[V0241] (intentional)
func log() [
]

func main() -> i32 [
    x = log()
    return 0
]
```

```text
error[V0241]: this expression has no value
 --> example.va:6:9
  |
6 |     x = log()
  |         ^^^^^ returns nothing
```

### V0242

**misplaced `yield`** (error). `yield` is used outside a region or `match` arm block.

Fix: Use `return` in functions.

<!-- fails -->
```vanta
// error[V0242] (intentional)
func f() -> i32 [
    yield 1
]
```

```text
error[V0242]: `yield` is only valid in a region or a match arm block
 --> example.va:3:5
  |
3 |     yield 1
  |     ^^^^^^^ nothing to yield to
  |
  = help: use `return` to leave a function

error[V0211]: function `f` can reach its end without returning a `i32`
 --> example.va:4:1
  |
4 | ]
  | ^ missing `return`
  |
  = help: add a `return` statement on every path
```

### V0243

**`break` outside a loop** (error). `break` or `continue` has no enclosing loop.

Fix: Use them only inside `while` or `each`.

<!-- fails -->
```vanta
// error[V0243] (intentional)
func main() -> i32 [
    break
    return 0
]
```

```text
error[V0243]: `break` outside of a loop
 --> example.va:3:5
  |
3 |     break
  |     ^^^^^ no enclosing loop
```

### V0244

**non-integer range** (error). Range bounds are not integers.

Fix: Use integer bounds; iterate floats with `while`.

<!-- fails -->
```vanta
// error[V0244] (intentional)
func main() -> i32 [
    each x in true..false [
    ]
    return 0
]
```

```text
error[V0244]: range bounds must be integers, found `bool`
 --> example.va:3:15
  |
3 |     each x in true..false [
  |               ^^^^^^^^^^^ not an integer
```

### V0245

**not iterable** (error). `each` cannot iterate over this type.

Fix: Iterate ranges, arrays, spans, strings, or types implementing `AsSpan[T]` or `Iterator[T]`.

<!-- fails -->
```vanta
// error[V0245] (intentional)
func main() -> i32 [
    n = 5
    each x in n [
    ]
    return 0
]
```

```text
error[V0245]: cannot iterate over `i32`
 --> example.va:4:15
  |
4 |     each x in n [
  |               ^ not iterable
  |
  = help: iterate over a range, array, span, str, or a type implementing `AsSpan` or `Iterator`
```

### V0246

**invalid range pattern** (error). A range pattern has non-integer bounds or matches nothing.

Fix: Use integer or character bounds with `lo <= hi`.

<!-- fails -->
```vanta
// error[V0246] (intentional)
func f(n: i32) -> i32 = match n [
    5..1: 1
    else: 0
]
```

```text
error[V0246]: this range pattern matches nothing
 --> example.va:3:5
  |
3 |     5..1: 1
  |     ^^^^ empty range
```

### V0247

**`none` pattern on non-optional** (error). `none` is matched against a value that is not optional.

Fix: Remove the arm or match an optional.

<!-- fails -->
```vanta
// error[V0247] (intentional)
func f(n: i32) -> i32 = match n [
    none: 0
    else: 1
]
```

```text
error[V0247]: `none` matches optional values, but this value is `i32`
 --> example.va:3:5
  |
3 |     none: 0
  |     ^^^^ not optional
```

### V0248

**wrong pattern arity** (error). `some`, `ok` and `err` take exactly one pattern.

Fix: Write `some(x)`.

<!-- fails -->
```vanta
// error[V0248] (intentional)
func f(x: i32?) -> i32 = match x [
    some(a, b): a
    none: 0
]
```

```text
error[V0248]: `some` takes one pattern
 --> example.va:3:5
  |
3 |     some(a, b): a
  |     ^^^^^^^^^^ wrong number of patterns

error[V0516]: cannot find `a` in this scope
 --> example.va:3:17
  |
3 |     some(a, b): a
  |                 ^ not found
  |
  = help: did you mean `x`?
```

### V0249

**unknown variant in pattern** (error). The pattern names a variant the type does not have.

Fix: Check the variant name.

<!-- fails -->
```vanta
// error[V0249] (intentional)
enum Color [
    Red
    Green
]

func f(c: Color) -> i32 = match c [
    Blue(x): 1
    else: 0
]
```

```text
error[V0249]: `Color` has no variant `Blue`
 --> example.va:8:5
  |
8 |     Blue(x): 1
  |     ^^^^ unknown variant
```

### V0250

**binding in alternative pattern** (error). Patterns joined with `|` cannot bind names.

Fix: Use separate arms.

<!-- fails -->
```vanta
// error[V0250] (intentional)
enum Shape [
    Circle(f64)
    Square(f64)
]

func size(s: Shape) -> f64 = match s [
    Circle(r) | Square(r): r
]
```

```text
error[V0250]: alternative patterns cannot bind names
 --> example.va:8:5
  |
8 |     Circle(r) | Square(r): r
  |     ^^^^^^^^^^^^^^^^^^^^^^^^ binding in `|` pattern
```

### V0251

**match arm block without `yield`** (error). A block arm of a `match` used as a value does not produce a value.

Fix: End the block with `yield value`.

<!-- fails -->
```vanta
// error[V0251] (intentional)
func f(n: i32) -> i32 = match n [
    0: [
        x = 1
    ]
    else: 2
]
```

```text
error[V0251]: this arm must produce a value with `yield`
 --> example.va:3:8
  |
3 |     0: [
  |        ^ no value
  |
  = help: end the block with `yield value`
```

### V0252

**non-exhaustive match** (error). Some values are not handled.

Fix: Add the missing arms or an `else` arm.

<!-- fails -->
```vanta
// error[V0252] (intentional)
func f(b: bool) -> i32 = match b [
    true: 1
]
```

```text
error[V0252]: match is not exhaustive: missing `false`
 --> example.va:2:26
  |
2 | func f(b: bool) -> i32 = match b [
  |                          ^^^^^^^^^ not all values are handled
  |
  = help: add arms for `false`, or an `else: ...` arm
```

## Ownership and borrowing

### V0301

**view stored where it cannot be tracked** (error). A `ref` is stored in a field, a view in a global variable or error type, or a view type is used as a generic argument where it could escape.

Fix: Store owned data (`String` instead of `str`) or a `ptr[T]` in unsafe code.

<!-- fails -->
```vanta
// error[V0301] (intentional)
type Holder [
    r: ref[i32]
]
```

```text
error[V0301]: a field cannot hold a `ref`
 --> example.va:3:8
  |
3 |     r: ref[i32]
  |        ^^^^^^^^ references are temporary
  |
  = help: store the value itself, or a `ptr[T]` in unsafe code
```

### V0302

**view outlives its source** (error). A view would point to a value that is dropped first, or a function returns a view of a local.

Fix: Return an owned value, or declare the source in an outer scope.

<!-- fails -->
```vanta
// error[V0302] (intentional)
func make() -> str [
    s = String.from("temporary")
    return s.as_str()
]
```

```text
error[V0302]: returns a view of local variable `s`, which is dropped when the function returns
 --> example.va:4:12
  |
4 |     return s.as_str()
  |            ^^^^^^^^^^ would dangle
  |
  = help: return an owned value (such as `String`) instead, or view data passed in by the caller
```

### V0303

**cannot copy owning elements** (error). `each x in` or `[v; n]` would copy elements that need drop.

Fix: Use `each ref x in`; build arrays of owning values element by element.

<!-- fails -->
```vanta
// error[V0303] (intentional)
func main() -> i32 [
    names: String[2] = [String.from("a"), String.from("b")]
    each n in names [
    ]
    return 0
]
```

```text
error[V0303]: elements of type `String` cannot be copied out of the collection
 --> example.va:4:10
  |
4 |     each n in names [
  |          ^ owns a resource
  |
  = help: iterate by reference: `each ref item in items`
```

### V0304

**`ref` of a temporary** (error). `ref` needs a variable, field or element.

Fix: Store the value in a variable first.

<!-- fails -->
```vanta
// error[V0304] (intentional)
func main() -> i32 [
    r = ref (1 + 2)
    return 0
]
```

```text
error[V0304]: `ref` needs a place (a variable, field or element)
 --> example.va:3:13
  |
3 |     r = ref (1 + 2)
  |             ^^^^^^^ not a place
```

### V0305

**move out of a place** (error). A value that needs drop would be moved out of a field, element, reference or borrowed parameter.

Fix: Move the whole value, clone it, use `memory.replace`, or take the parameter as `own`.

<!-- fails -->
```vanta
// error[V0305] (intentional)
func keep(own s: String) [
]

func pass(s: String) [
    keep(s)
]
```

```text
error[V0305]: cannot move out of borrowed parameter `s`
 --> example.va:6:10
  |
6 |     keep(s)
  |          ^ parameter is borrowed
  |
  = help: take ownership: `own s: String`
```

### V0306

**`mut` argument is not a place** (error). A `mut` parameter needs a variable, field or element.

Fix: Store the value in a variable first.

<!-- fails -->
```vanta
// error[V0306] (intentional)
func bump(mut x: i32) [
    x += 1
]

func main() -> i32 [
    bump(5)
    return 0
]
```

```text
error[V0306]: a `mut` parameter needs a variable, field or element
 --> example.va:7:10
  |
7 |     bump(5)
  |          ^ temporary value
  |
  = help: store the value in a variable first
```

### V0307

**overlapping `mut` argument** (error). A value passed as `mut` is also used by another argument of the same call.

Fix: Copy the other argument into a variable first.

<!-- fails -->
```vanta
// error[V0307] (intentional)
func append(mut dst: String, src: str) [
    dst.push(src)
]

func main() -> i32 [
    mut s = String.from("ab")
    append(s, s.as_str())
    return 0
]
```

```text
error[V0307]: `s` is passed as `mut` and also used in another argument
 --> example.va:8:15
  |
8 |     append(s, s.as_str())
  |            - mutable borrow here
  |               ^^^^^^^^^^ overlapping access
  |
  = help: a value borrowed mutably must not be accessed any other way during the call
```

### V0308

**write to read-only value** (error). A local declared without `mut`, a read-only parameter, a view or a reference is changed.

Fix: Declare the local with `mut`, declare the parameter `mut` (or wrap the change in `claim mut p [ ... ]`).

<!-- fails -->
```vanta
// error[V0308] (intentional)
func grow(s: String) [
    s.push("!")
]
```

```text
error[V0308]: cannot call a mutating method on parameter `s`: parameters are read-only
 --> example.va:3:5
  |
3 |     s.push("!")
  |     ^^^^^^^^^^^ read-only parameter
  |
  = help: claim it for the change: `claim mut s [ ... ]`, or declare `mut s`
```

<!-- fails -->
```vanta
// error[V0308] (intentional)
func main() -> i32 [
    total = 1
    total += 2
    return total
]
```

```text
error[V0308]: cannot assign to `total`: it was declared without `mut`
 --> example.va:4:5
  |
3 |     total = 1
  |     ----- declared here
4 |     total += 2
  |     ^^^^^ cannot change
  |
  = help: declare it with `mut total = ...` if it changes
```

### V0309

**use while borrowed** (error). A value is moved, reassigned or changed while a view of it is still in scope, or claimed twice.

Fix: Finish using the view first; views end at the end of their block.

<!-- fails -->
```vanta
// error[V0309] (intentional)
func main() -> i32 [
    s = String.from("abc")
    v = s.as_str()
    t = s
    return 0
]
```

```text
error[V0309]: cannot move `s` while it is borrowed by a view
 --> example.va:5:9
  |
4 |     v = s.as_str()
  |     - borrowed by a view here
5 |     t = s
  |         ^ `s` is in use
  |
  = help: finish using the borrow first; borrows end at the end of their block
```

### V0310

**assignment to constant** (error). A constant is assigned.

Fix: Use a local variable, or a `var` global in unsafe code.

<!-- fails -->
```vanta
// error[V0310] (intentional)
const LIMIT = 10

func main() -> i32 [
    LIMIT = 11
    return 0
]
```

```text
error[V0310]: cannot assign to constant `LIMIT`
 --> example.va:5:5
  |
5 |     LIMIT = 11
  |     ^^^^^ constant
```

### V0311

**assignment to a non-variable name** (error). The name of a function, type or module is used as a variable.

Fix: Choose another variable name.

<!-- fails -->
```vanta
// error[V0311] (intentional)
func total() -> i32 = 0

func main() -> i32 [
    total = 5
    return 0
]
```

```text
error[V0311]: `total` is a function; choose another variable name
 --> example.va:5:5
  |
5 |     total = 5
  |     ^^^^^ name already in use
```

### V0312

**invalid assignment target** (error). The left side of `=` is not a place.

Fix: Assign to a variable, field or element.

<!-- fails -->
```vanta
// error[V0312] (intentional)
func main() -> i32 [
    x = 1
    x + 1 = 3
    return 0
]
```

```text
error[V0312]: cannot assign to this expression
 --> example.va:4:5
  |
4 |     x + 1 = 3
  |     ^^^^^ not a variable, field or element
```

### V0313

**invalid `each ref`** (error). `each ref` is used on a range, a string or an iterator.

Fix: Use plain `each`.

<!-- fails -->
```vanta
// error[V0313] (intentional)
func main() -> i32 [
    each ref i in 0..3 [
    ]
    return 0
]
```

```text
error[V0313]: `each ref` needs a collection, not a range
 --> example.va:3:19
  |
3 |     each ref i in 0..3 [
  |                   ^^^^ range
```

### V0314

**invalid `claim` target** (error). `claim` needs a variable, parameter or field.

Fix: Claim a named place.

<!-- fails -->
```vanta
// error[V0314] (intentional)
func main() -> i32 [
    claim mut 5 [
    ]
    return 0
]
```

```text
error[V0314]: `claim` needs a variable, parameter or field
 --> example.va:3:15
  |
3 |     claim mut 5 [
  |               ^ not claimable
```

### V0315

**use after move** (error). A value is used after it was moved on some path (including an earlier loop iteration).

Fix: Assign a new value first, clone before moving, or pass it as a borrow.

<!-- fails -->
```vanta
// error[V0315] (intentional)
func keep(own s: String) [
]

func main() -> i32 [
    s = String.from("x")
    keep(s)
    keep(s)
    return 0
]
```

```text
error[V0315]: use of moved value `s`
 --> example.va:8:10
  |
7 |     keep(s)
  |          - value moved here
8 |     keep(s)
  |          ^ used after move
  |
  = help: assign a new value to `s` before using it again, or pass it without moving if the callee only reads it
```

### V0316

**move inside `defer`** (error). Deferred code cannot move a value declared outside it.

Fix: Move the value before the `defer`, or borrow it.

<!-- fails -->
```vanta
// error[V0316] (intentional)
func keep(own s: String) [
]

func main() -> i32 [
    s = String.from("x")
    defer keep(s)
    return 0
]
```

```text
error[V0316]: `defer` cannot move `s`, which is declared outside it
 --> example.va:7:16
  |
7 |     defer keep(s)
  |                ^ moved inside defer
  |
  = help: deferred code runs when the block ends; it may only borrow outer values
```

### V0317

**use before assignment** (error). A local declared without a value is read before it is assigned on every path. Arrays declared without a value are zero-filled and exempt.

Fix: Assign it on every path, or give it an initial value.

<!-- fails -->
```vanta
// error[V0317] (intentional)
func pick(flag: bool) -> i32 [
    x: i32
    when (flag) [
        x = 1
    ]
    return x
]
```

```text
error[V0317]: `x` is used before it is assigned a value
 --> example.va:7:12
  |
3 |     x: i32
  |     ------ declared here without a value
...
7 |     return x
  |            ^ used here
  |
  = help: give `x` an initial value, or assign it on every path before this use
```

## Compile-time evaluation

### V0401

**invalid compile-time condition** (error). A `compile when` condition is not a boolean built from target and build values.

Fix: Use `target.os`, `target.arch` and `build.*` with `== != && || !`.

<!-- fails -->
```vanta
// error[V0401] (intentional)
compile when (5) [
    const A = 1
]
```

```text
error[V0401]: unsupported compile-time condition
 --> example.va:2:15
  |
2 | compile when (5) [
  |               ^ use `target.os`, `target.arch`, `build.debug`, `build.freestanding` or `build.test` with `==`, `&&`, `||`, `!`
```

### V0402

**not a constant expression** (error). An array length or constant uses a value that is not constant, or invalid constant arithmetic.

Fix: Use literals, constants and `sizeof`.

<!-- fails -->
```vanta
// error[V0402] (intentional)
func main() -> i32 [
    n = 4
    xs: i32[n]
    return 0
]
```

```text
error[V0402]: `n` is not a constant
 --> example.va:4:13
  |
4 |     xs: i32[n]
  |             ^ expected a constant expression
```

### V0403

**not evaluable at compile time** (error). A constant or static assertion uses something that cannot be evaluated at compile time: a function that does I/O, allocates, calls C or uses `unsafe` code, a variable, or a constant that depends on itself.

Fix: Compute the value in `main` instead, or remove the part that cannot run at compile time. The message names the calls that led to it.

<!-- fails -->
```vanta
// error[V0403] (intentional)
use std.collections [List]

func count() -> usize [
    mut items = List[i32]()
    items.push(1)
    return items.len()
]

const COUNT = count()
```

```text
error[V0403]: constant value must be computable at compile time
  --> example.va:10:15
   |
10 | const COUNT = count()
   |               ^^^^^^^ calls the initializer `List.init`, which cannot run at compile time (reached through `main.count`)
```

### V0404

**static assertion failed** (error). A compile-time `assert` is false.

Fix: Fix the constant or the assertion.

<!-- fails -->
```vanta
// error[V0404] (intentional)
const SIZE = 10

assert SIZE % 4 == 0, "SIZE must be a multiple of 4"
```

```text
error[V0404]: compile-time assertion failed: SIZE must be a multiple of 4
 --> example.va:4:8
  |
4 | assert SIZE % 4 == 0, "SIZE must be a multiple of 4"
  |        ^^^^^^^^^^^^^ evaluated to false
  |
  = note: the left side is 2 and the right side is 0
```

### V0405

**type requirement violated** (error). Generic arguments do not satisfy the type's `require` clause. The error points at the requirement, not at the use.

Fix: Choose arguments that satisfy it.

<!-- fails -->
```vanta
// error[V0405] (intentional)
type Ring[N: usize] require N > 0 [
    data: i32[N]
]

func main() -> i32 [
    r = Ring[0]()
    return 0
]
```

```text
error[V0405]: `Ring[0]` violates its requirement `require N > 0`
 --> example.va:2:6
  |
2 | type Ring[N: usize] require N > 0 [
  |      ^^^^ requirement declared here
  |
  = help: choose generic arguments that satisfy the requirement
```

### V0406

**division by zero in a constant** (error). A division or remainder by a constant zero.

Fix: Fix the divisor.

<!-- fails -->
```vanta
// error[V0406] (intentional)
func main() -> i32 [
    x = 10 / 0
    return 0
]
```

```text
error[V0406]: division by zero in a constant expression
 --> example.va:3:9
  |
3 |     x = 10 / 0
  |         ^^^^^^ divides by zero
```

### V0407

**non-assertion in `compile` block** (error). Inside functions, `compile [ ... ]` may contain only assertions.

Fix: Move other code out of the block.

<!-- fails -->
```vanta
// error[V0407] (intentional)
func main() -> i32 [
    compile [
        x = 1
    ]
    return 0
]
```

```text
error[V0407]: only `assert` is allowed in a `compile` block inside a function
 --> example.va:4:9
  |
4 |         x = 1
  |         ^^^^^ not a compile-time statement
```

## Names, modules and declarations

### V0500

**cannot read source file** (error). A module's file exists but cannot be read.

Fix: Check file permissions.

Produced when `src/geometry.va` exists but has no read permission:

```text
error[V0500]: cannot read /home/user/p/src/geometry.va: Permission denied (os error 13)
```

### V0501

**module not found** (error). No file or directory matches a `use` path.

Fix: Check the path; modules are `src/a/b.va` for `use a.b`.

<!-- fails -->
```vanta
// error[V0501] (intentional)
use geometry.shapes
```

```text
error[V0501]: module `geometry.shapes` not found
 --> example.va:2:1
  |
2 | use geometry.shapes
  | ^^^^^^^^^^^^^^^^^^^ no such module
  |
  = help: module `geometry.shapes` is looked up as `geometry/shapes.va` or a `geometry/shapes/` directory under the source root and dependencies
```

### V0502

**invalid or missing `main`** (error). The entry module has no `main`, or `main` has parameters or a return type other than `i32`, nothing, `i32 ! E` or `void ! E`.

Fix: Write `func main() -> i32 [ ... ]`; read arguments with `std.env`. `vanta check` reports a wrong signature; a missing `main` is reported by `vanta build` and `vanta run`.

<!-- skip -->
```vanta
func main(argc: i32) -> i32 [  // error[V0502] (intentional)
    return 0
]
```

```text
error[V0502]: `main` must take no parameters and return `i32`, nothing, or a result of those
 --> example.va:1:1
  |
1 | func main(argc: i32) -> i32 [
  | ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ invalid entry point
  |
  = help: use `func main() -> i32 [ ... ]` or `func main() -> i32 ! E [ ... ]`; read arguments with `env.args()`
```

### V0503

**built-in type name reused** (error). A declaration uses the name of a built-in type.

Fix: Choose another name.

<!-- fails -->
```vanta
// error[V0503] (intentional)
type str [
    x: i32
]
```

```text
error[V0503]: `str` is a built-in type name
 --> example.va:2:6
  |
2 | type str [
  |      ^^^ choose another name
```

### V0504

**duplicate declaration** (error). A name is declared twice in the same scope (items, fields, variants, parameters, locals). A local cannot reuse the name of a variable in an enclosing block either.

Fix: Rename or remove one declaration.

<!-- fails -->
```vanta
// error[V0504] (intentional)
func main() -> i32 [
    x: i32 = 1
    x: i32 = 2
    return 0
]
```

```text
error[V0504]: `x` is already declared in this block
 --> example.va:4:5
  |
3 |     x: i32 = 1
  |     - first declared here
4 |     x: i32 = 2
  |     ^ declared again
  |
  = help: assign to change it: `x = ...`, or choose another name
```

### V0506

**not visible** (error). The item or member is private, or not public in another package.

Fix: Mark it `public`, or use a public API.

In a project `p` whose `src/shapes.va` declares `private func helper() -> i32 = 1`, and `src/main.va` calls `shapes.helper()`:

```text
error[V0506]: `helper` is not visible outside module `shapes`
 --> src/main.va:6:19
  |
6 |     return shapes.helper()
  |                   ^^^^^^ not visible here
  |
  = help: mark it `public`, or `internal` to share it only within its package
```

### V0507

**no such item in module** (error). The module has no item of this name.

Fix: Check the name and that the item is public.

<!-- fails -->
```vanta
// error[V0507] (intentional)
use std.io

func main() -> i32 [
    io.println("x")
    return 0
]
```

```text
error[V0507]: module `std.io` has no function `println`
 --> example.va:5:8
  |
5 |     io.println("x")
  |        ^^^^^^^ not found
  |
  = help: did you mean `print`?
```

### V0508

**`Self` outside a type** (error). `Self` is used outside a type, interface or impl.

Fix: Write the type name.

<!-- fails -->
```vanta
// error[V0508] (intentional)
func make() -> Self [
    return 0
]
```

```text
error[V0508]: `Self` is only available inside a type, interface or impl
 --> example.va:2:16
  |
2 | func make() -> Self [
  |                ^^^^ no `Self` here
```

### V0509

**expected a type** (error). A value, module, interface or constant parameter is used where a type is required.

Fix: Use a type; for interfaces use `dyn[I]` or a generic bound.

<!-- fails -->
```vanta
// error[V0509] (intentional)
interface Named [
    func name() -> str
]

func show(x: Named) [
]
```

```text
error[V0509]: `Named` is an interface, not a type
 --> example.va:6:14
  |
6 | func show(x: Named) [
  |              ^^^^^ expected a type
  |
  = help: use a generic parameter `T: Named` for static dispatch, or `dyn[Named]` for dynamic dispatch
```

### V0510

**unknown type** (error). No type of this name is in scope.

Fix: Check the spelling or add a `use`.

<!-- fails -->
```vanta
// error[V0510] (intentional)
func f(x: Strng) [
]
```

```text
error[V0510]: cannot find type `Strng` in this scope
 --> example.va:2:11
  |
2 | func f(x: Strng) [
  |           ^^^^^ not found
  |
  = help: did you mean `String`?
```

### V0511

**recursive alias** (error). An alias refers to itself.

Fix: Define a type instead.

<!-- fails -->
```vanta
// error[V0511] (intentional)
alias Loop = Loop
```

```text
error[V0511]: alias `Loop` refers to itself
 --> example.va:2:7
  |
2 | alias Loop = Loop
  |       ^^^^ cyclic alias
```

### V0512

**not an interface** (error). A bound or `impl` names something that is not an interface.

Fix: Use an interface.

<!-- fails -->
```vanta
// error[V0512] (intentional)
type P [
    x: i32
]

func f[T: P](x: T) [
]
```

```text
error[V0512]: a bound must be an interface
 --> example.va:6:11
  |
6 | func f[T: P](x: T) [
  |           ^ not an interface
```

### V0513

**misplaced `self` or manual marker impl** (error). `self` is used outside a method, or a compiler-implemented marker interface such as `Copy` is implemented by hand.

Fix: Use `self` only in methods; marker interfaces are automatic.

<!-- fails -->
```vanta
// error[V0513] (intentional)
func f() -> i32 [
    return self.x
]
```

```text
error[V0513]: `self` is only available inside methods
 --> example.va:3:12
  |
3 |     return self.x
  |            ^^^^ no `self` here
```

### V0515

**type used as a value** (error). A type or module name is used where a value is expected.

Fix: Construct a value: `Point(...)`.

<!-- fails -->
```vanta
// error[V0515] (intentional)
type P [
    x: i32
]

func main() -> i32 [
    v = P
    return 0
]
```

```text
error[V0515]: `P` is a type, not a value
 --> example.va:7:9
  |
7 |     v = P
  |         ^ not a value
  |
  = help: call a function or construct a value, e.g. `io.print(...)` or `Point(x: 1, y: 2)`
```

### V0516

**unknown name** (error). No variable, function or constant of this name is in scope.

Fix: Check the spelling or add a `use`.

<!-- fails -->
```vanta
// error[V0516] (intentional)
func main() -> i32 [
    y = undefined_name + 1
    return 0
]
```

```text
error[V0516]: cannot find `undefined_name` in this scope
 --> example.va:3:9
  |
3 |     y = undefined_name + 1
  |         ^^^^^^^^^^^^^^ not found
```

### V0517

**unknown associated item** (error). The type has no static function, variant or constant of this name.

Fix: Check the name.

<!-- fails -->
```vanta
// error[V0517] (intentional)
type P [
    x: i32
]

func main() -> i32 [
    p = P.create()
    return 0
]
```

```text
error[V0517]: type `P` has no function `create`
 --> example.va:7:11
  |
7 |     p = P.create()
  |           ^^^^^^ not found
```

### V0518

**unknown field** (error). The type has no field of this name. For a field of a component used in a constructor, the help shows how to name the component.

Fix: Check the name, or construct the component: `Position: Position(x: ...)`.

<!-- fails -->
```vanta
// error[V0518] (intentional)
type Position [
    x: f64 = 0.0
]

type Player with Position [
    hp: i32 = 100
]

func main() -> i32 [
    p = Player(x: 1.0)
    return 0
]
```

```text
error[V0518]: `Player` has no field `x`
  --> example.va:11:16
   |
11 |     p = Player(x: 1.0)
   |                ^ unknown field
   |
   = help: `x` belongs to the component `Position`: write `Position: Position(x: ...)`
```

### V0519

**ambiguous promoted field** (error). Two components have a field of the same name.

Fix: Name the component: `value.A.x`.

<!-- fails -->
```vanta
// error[V0519] (intentional)
type A [
    x: i32 = 0
]

type B [
    x: i32 = 0
]

type C with A, B [
    z: i32 = 0
]

func main() -> i32 [
    c = C()
    return c.x
]
```

```text
error[V0519]: field `x` is ambiguous: it exists in both `A` and `B`
  --> example.va:16:14
   |
16 |     return c.x
   |              ^ ambiguous
   |
   = help: name the component: `value.A.x`
```

### V0520

**property access not allowed** (error). A property without a setter is assigned, or one without a getter is read.

Fix: Add `set(v) [ ... ]` or `get`.

<!-- fails -->
```vanta
// error[V0520] (intentional)
type T [
    c: f64 = 0.0
    property f: f64 [
        get = c * 2.0
    ]
]

func main() -> i32 [
    t = T()
    t.f = 1.0
    return 0
]
```

```text
error[V0520]: property `f` is read-only
  --> example.va:11:7
   |
11 |     t.f = 1.0
   |       ^ no setter
```

## Regions and tactics

### V0601

**invalid tactic argument** (error). A tactic got an argument it does not take, or `unroll` got a factor outside 1..64.

Fix: Use `unroll(1)` to `unroll(64)`; other tactics take no argument.

<!-- fails -->
```vanta
// error[V0601] (intentional)
func sum(xs: span[f64]) -> f64 [
    region total [
        mut acc = 0.0
        each x in xs [ acc += x ]
        yield acc
    ] -> result by unroll(100)
    return result
]
```

```text
error[V0601]: `unroll` takes a factor between 1 and 64
 --> example.va:7:20
  |
7 |     ] -> result by unroll(100)
  |                    ^^^^^^^^^^^ invalid factor
```

### V0602

**unknown tactic** (error). The tactic name is not known.

Fix: Use inline, noinline, hot, cold, simd, parallel, reduce, unroll or fuse.

<!-- fails -->
```vanta
// error[V0602] (intentional)
func sum(xs: span[f64]) -> f64 [
    region total [
        mut acc = 0.0
        each x in xs [ acc += x ]
        yield acc
    ] -> result by vectorize
    return result
]
```

```text
error[V0602]: unknown tactic `vectorize`
 --> example.va:7:20
  |
7 |     ] -> result by vectorize
  |                    ^^^^^^^^^ not a tactic
  |
  = help: available tactics: inline, noinline, hot, cold, simd, parallel, reduce, unroll(n), fuse
```

### V0603

**tactic does not apply** (error). The tactic cannot be used on this construct (for example `simd` on a function, `inline` on a region).

Fix: See the tactic table in spec.md.

<!-- fails -->
```vanta
// error[V0603] (intentional)
func f() -> i32 [
    return 1
] by simd
```

```text
error[V0603]: tactic `simd` does not apply to a function
 --> example.va:4:6
  |
4 | ] by simd
  |      ^^^^ not applicable
  |
  = help: functions accept inline, noinline, hot and cold
```

### V0604

**conflicting tactics** (error). A tactic is repeated, or two contradict each other.

Fix: Keep one.

<!-- fails -->
```vanta
// error[V0604] (intentional)
func f() -> i32 [
    return 1
] by [hot, cold]
```

```text
error[V0604]: `hot` and `cold` contradict each other
 --> example.va:4:7
  |
4 | ] by [hot, cold]
  |       ^^^ conflicting tactics
```

### V0605

**leaving a region** (error). `return`, `fail` or `try` would leave a region.

Fix: Yield a value and handle it after the region.

<!-- fails -->
```vanta
// error[V0605] (intentional)
func f() -> i32 [
    region r [
        return 1
    ]
    return 0
]
```

```text
error[V0605]: `return` cannot leave a region
 --> example.va:4:9
  |
4 |         return 1
  |         ^^^^^^^^ inside a region
  |
  = help: produce the region's result with `yield` and return after the region
```

### V0606

**`parallel` on a loop** (error). `parallel` applies to regions, not loops.

Fix: Wrap the loop in a region: `region r [ ... ] by parallel`.

<!-- fails -->
```vanta
// error[V0606] (intentional)
func main() -> i32 [
    each i in 0..10 [
    ] by parallel
    return 0
]
```

```text
error[V0606]: `parallel` applies to regions, not to individual loops
 --> example.va:3:5
  |
3 |     each i in 0..10 [
  |     ^^^^^^^^^^^^^^^^^ not supported here
  |
  = help: wrap the loop in `region name [ ... ] by parallel`
```

### V0607

**`simd` on `while`** (warning). Vectorizers rarely handle loops with unknown trip counts; the tactic is only a hint.

Fix: Use an `each` loop over a range.

<!-- warns -->
```vanta
// warning[V0607] (intentional)
func main() -> i32 [
    mut i = 0
    while (i < 10) [
        i += 1
    ] by simd
    return 0
]
```

```text
warning[V0607]: `simd` on a `while` loop is only a hint; vectorizers rarely handle unknown trip counts
 --> example.va:4:5
  |
4 |     while (i < 10) [
  |     ^^^^^^^^^^^^^^^^ hint
```

### V0608

**region output mismatch** (error). A region names an output but does not yield one (or not on every path), or yields without naming one.

Fix: Add `yield value` or `-> name` consistently.

<!-- fails -->
```vanta
// error[V0608] (intentional)
func f() -> i32 [
    region r [
        x = 1
    ] -> out
    return out
]
```

```text
error[V0608]: region `r` names an output but never yields a value
 --> example.va:5:10
  |
5 |     ] -> out
  |          ^^^ no `yield`
  |
  = help: produce the output with `yield value` at the end of the region

error[V0516]: cannot find `out` in this scope
 --> example.va:6:12
  |
6 |     return out
  |            ^^^ not found
```

### V0609

**tactic needs a loop** (error). `simd`, `unroll`, `reduce` or `parallel` is used on a region without a loop.

Fix: Put the loop inside the region.

<!-- fails -->
```vanta
// error[V0609] (intentional)
func f() -> i32 [
    region r [
        yield 1
    ] -> out by simd
    return out
]
```

```text
error[V0609]: tactic `simd` needs a loop in region `r`
 --> example.va:3:5
  |
3 |     region r [
  |     ^^^^^^^^^^ no loop to transform
```

### V0610

**invalid reduction** (error). The region does not have the reduction shape: one accumulator declared in the region, one `each` loop, updates with `+= *= &= |= ^=` only, accumulator yielded.

Fix: Rewrite the loop to that shape, or drop `reduce`.

<!-- fails -->
```vanta
// error[V0610] (intentional)
func sum(xs: span[f64]) -> f64 [
    region total [
        mut acc = 0.0
        each x in xs [ acc = acc + x ]
        yield acc
    ] -> result by reduce
    return result
]
```

```text
error[V0610]: region `total` is not a reduction: the accumulator is read inside the loop
 --> example.va:3:5
  |
3 |     region total [
  |     ^^^^^^^^^^^^^^ `by reduce` cannot apply
  |
  = help: a reduction declares an accumulator, updates it in one `each` loop with `+=`, `*=`, `&=`, `|=`, `^=` or `math.min`/`math.max`, and yields it
```

### V0611

**region cannot run in parallel** (error). The parallel region does not have one `each` loop over a range, array or span, or the loop breaks, uses `unsafe`, `defer`, `spawn` or indirect calls, or writes shared state.

Fix: Simplify the loop; use `reduce` for accumulators.

<!-- fails -->
```vanta
// error[V0611] (intentional)
func f(n: i64) -> i64 [
    region r [
        mut total: i64 = 0
        each i in 0..n [
            when (i > 5) [ break ]
            total += i
        ]
        yield total
    ] -> out by [parallel, reduce]
    return out
]
```

```text
error[V0611]: region `r` cannot run in parallel: iterations cannot `break` or `continue` across threads
  --> example.va:3:5
   |
 3 |     region r [
   |     ^^^^^^^^^^ `by parallel` rejected
   |
   = help: a parallel region is one `each` loop whose iterations only write their own element (`each ref`) or variables declared inside the loop
```

### V0612

**`fuse` not implemented** (warning). `fuse` is accepted but has no effect in 0.2.

Fix: Remove it.

<!-- warns -->
```vanta
// warning[V0612] (intentional)
func sum(xs: span[f64]) -> f64 [
    region total [
        mut acc = 0.0
        each x in xs [ acc += x ]
        yield acc
    ] -> result by fuse
    return result
]
```

```text
warning[V0612]: `fuse` is not implemented in Vanta 0.2 and has no effect
 --> example.va:3:5
  |
3 |     region total [
  |     ^^^^^^^^^^^^^^ ignored tactic
  |
  = help: the region runs as written
```

### V0613

**region writes outer local** (error). A region changes a local declared outside it without claiming it.

Fix: Yield the new value, or wrap the write in `claim mut name [ ... ]`.

<!-- fails -->
```vanta
// error[V0613] (intentional)
func f() -> i32 [
    count = 0
    region r [
        count = 1
    ]
    return count
]
```

```text
error[V0613]: a region cannot assign to `count`, which is declared outside it
 --> example.va:5:9
  |
5 |         count = 1
  |         ^^^^^ outside the region
  |
  = help: produce results with `yield`, or `claim mut` the variable inside the region
```

## Concurrency

### V0701

**threads in freestanding build** (error). `spawn` and `parallel` need threads, which freestanding builds do not have.

Fix: Remove them from freestanding code.

Built with `vanta build --target freestanding example.va`:

<!-- skip -->
```vanta
func work() -> i32 = 1

export "f" func f() -> i32 [
    task t = spawn work()  // error[V0701] in freestanding builds
    return await t
]
```

```text
error[V0701]: `spawn` needs threads, which freestanding builds do not have
 --> example.va:4:14
  |
4 |     task t = spawn work()
  |              ^^^^^^^^^^^^ no threads
```

### V0702

**invalid `spawn`** (error). `spawn` needs a direct call of a function, not a method or other expression.

Fix: Wrap the method call in a function and spawn that.

<!-- fails -->
```vanta
// error[V0702] (intentional)
func work() -> i32 = 1

func main() -> i32 [
    f = work
    task t = spawn f
    return await t
]
```

```text
error[V0702]: `spawn` needs a function call
 --> example.va:6:20
  |
6 |     task t = spawn f
  |                    ^ not a call
  |
  = help: write `spawn work(arguments)`
```

### V0703

**unsafe task argument** (error). A task argument is `mut`, or a raw pointer passed without `unsafe`.

Fix: Pass values by copy or move; use `std.sync` for shared state.

<!-- fails -->
```vanta
// error[V0703] (intentional)
func fill(mut x: i32) [
    x = 1
]

func main() -> i32 [
    mut v = 0
    task t = spawn fill(v)
    await t
    return v
]
```

```text
error[V0703]: a spawned task cannot borrow a value mutably
 --> example.va:8:25
  |
8 |     task t = spawn fill(v)
  |                         ^ `mut` argument
  |
  = help: pass the value with `own`, or give each task its own data
```

### V0704

**invalid `await` or `task`** (error). `await` is applied to something that is not a task, or `task` is not given a `spawn`.

Fix: Await `task[T]` values.

<!-- fails -->
```vanta
// error[V0704] (intentional)
func main() -> i32 [
    x = 5
    y = await x
    return 0
]
```

```text
error[V0704]: `await` needs a task, found `i32`
 --> example.va:4:15
  |
4 |     y = await x
  |               ^ not a task
```

### V0705

**task dropped immediately** (error). A spawned task's handle is discarded, so it would be joined at once.

Fix: Keep it: `task t = spawn f()`, then `await t`.

<!-- fails -->
```vanta
// error[V0705] (intentional)
func work() -> i32 = 1

func main() -> i32 [
    spawn work()
    return 0
]
```

```text
error[V0705]: a spawned task must be kept and awaited
 --> example.va:5:5
  |
5 |     spawn work()
  |     ^^^^^^^^^^^^ task dropped immediately
  |
  = help: write `task t = spawn work()` and later `await t`
```

## Unsafe code

### V0801

**invalid extern or export function** (error). An `extern` function has a body or generic parameters, or an `export` function is generic.

Fix: Declare extern functions without a body; export only non-generic functions.

<!-- fails -->
```vanta
// error[V0801] (intentional)
extern "abs" func c_abs(x: i32) -> i32 [
    return x
]
```

```text
error[V0801]: an `extern` function cannot have a body
 --> example.va:2:14
  |
2 | extern "abs" func c_abs(x: i32) -> i32 [
  |              ^^^^^^^^^^^^^^^^^^^^^^^^^^^ declared here
  |
  = help: use `export` to define a function callable from C
```

### V0802

**global variable needs `unsafe`** (error). Mutable globals can be accessed only in unsafe code.

Fix: Wrap the access in `unsafe [ ... ]`, or pass the value as a parameter.

<!-- fails -->
```vanta
// error[V0802] (intentional)
var hits: i32 = 0

func main() -> i32 [
    hits += 1
    return 0
]
```

```text
error[V0802]: access to global variable `hits` requires `unsafe`
 --> example.va:5:5
  |
5 |     hits += 1
  |     ^^^^ mutable global
  |
  = help: wrap the access in `unsafe [ ... ]`; mutable globals are shared state the compiler cannot check
```

### V0803

**raw memory operation needs `unsafe`** (error). Reading, writing, indexing, offsetting or casting raw pointers, `raw_span`, `raw_str` and volatile access need `unsafe`.

Fix: Wrap the operation in `unsafe [ ... ]` after checking its requirements.

<!-- fails -->
```vanta
// error[V0803] (intentional)
func main() -> i32 [
    x = 5
    p = addr(x)
    y = p[0]
    return 0
]
```

```text
error[V0803]: indexing a raw pointer requires `unsafe`
 --> example.va:5:9
  |
5 |     y = p[0]
  |         ^^^^ raw pointer
  |
  = help: pointer indexing is not bounds-checked; wrap it in `unsafe [ ... ]` or use a span
```

### V0804

**call needs `unsafe`** (error). Calling an `extern` function or an `unsafe func` needs `unsafe`.

Fix: Wrap the call in `unsafe [ ... ]`, or call a safe wrapper.

<!-- fails -->
```vanta
// error[V0804] (intentional)
extern "abs" func c_abs(x: i32) -> i32

func main() -> i32 [
    return c_abs(-3)
]
```

```text
error[V0804]: calling an `extern` function requires `unsafe`
 --> example.va:5:12
  |
5 |     return c_abs(-3)
  |            ^^^^^^^^^ `c_abs` is not checked by the compiler
  |
  = help: wrap the call in `unsafe [ ... ]` after making sure its requirements hold, or call a safe wrapper from the standard library
```

## Back end

### V0901

**C compiler rejected generated code** (error). The generated C failed to compile. This is always a bug in the Vanta compiler. It is reported by `vanta build`/`run`, not by `vanta check`.

Fix: Report it with the program; try rewriting the expression in the meantime.

This program hits a known 0.2 bug (float `%` on two literals) and is reported by `vanta build example.va`:

<!-- skip -->
```vanta
use std.io

func main() -> i32 [
    io.print(7.5 % 2.0)  // error[V0901] when built (compiler bug)
    return 0
]
```

```text
error[V0901]: the C compiler rejected the generated code
/home/user/example.va: In function ‘vt_main_main_1’:
/home/user/example.va:4:35: error: invalid operands to binary % (have ‘double’ and ‘double’)
    4 |     io.print(7.5 % 2.0)
      |                                   ^
  = help: this is a bug in the Vanta compiler; please report it with the program that triggers it
```

The C compiler's own message follows the headline.
