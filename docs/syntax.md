# Vanta syntax cheat sheet

Vanta 0.30 groundwork adds `int`, `float`, and `string` as simple names for
`i64`, `f64`, and the read-only `str` view. Exact-width types remain available.
`using` is accepted with the existing module import behavior. See the
[v0.30 work page](v0.30.md) for the planned `use`/`using` distinction.

One example per construct. Every block on this page compiles with Vanta 0.2.
Blocks that contain only statements are fragments: they compile when placed
inside `func main() -> i32 [ ... ]` of a file that has `use std.io`.
For the rules behind each construct, see the [language reference](spec.md).

## Brackets and punctuation

| Symbol | Meaning |
|---|---|
| `( )` | parameters, arguments, grouping, conditions of `when` and `while` |
| `[ ]` after whitespace | a block or an array literal |
| `[ ]` directly after a token | indexing, slicing, generic arguments, array types (`xs[0]`, `List[i32]`, `u8[16]`) |
| `:` | type annotation, named argument, match arm |
| `->` | return type, region output |
| `!` after a return type | error type: `-> T ! E` |
| `?` after a type | optional type: `i32?` |

There are no braces and no required semicolons. A statement ends at a line
break, a `;`, or a closing `]`. Indentation has no meaning.

```vanta
x = 1; y = 2
when (x < y) [ io.print("less") ]
```

An expression continues onto the next line inside `( )` and array literals,
after a binary operator, and when the next line starts with `.`:

```vanta
total = 1 +
    2 +
    3
text = String.from("abc")
    .clone()
```

## Comments

```vanta
// line comment
/* block comment /* nested */ still a comment */
/// documentation comment for the next item, shown by `vanta doc`
func documented() [
]
```

## Files and modules

```vanta
module tools.text        // optional; names this module
use std.io               // the module is then reachable as `io`
use std.strings as s     // renamed
use std.collections [List, Map]   // import names directly
```

## Locals and constants

```vanta
name = "ada"         // declares `name`; it cannot change afterwards
mut count = 0        // `mut` declares a local that can change
count = count + 1    // assigns, because `count` already exists
ratio: f64 = 2       // `name: T = value` declares with a type
mut total: i64 = 0
buffer: u8[64]       // declared without a value: zero-filled, can be assigned
const KB = 1024      // a local constant
count += 5
```

## Global declarations

```vanta
const MAX_USERS: i32 = 64     // compile-time constant
var request_count: i64 = 0    // mutable global: every access needs `unsafe`
alias Bytes = span[u8]        // another name for a type
type UserId = distinct u64    // a new type with the representation of u64
```

## Functions

```vanta
use std.io

func add(a: i32, b: i32) -> i32 [
    return a + b
]

func mul(a, b: i32) -> i32 = a * b       // expression body; `a, b` share a type

func log(message: str) [                  // no return type: returns nothing
    io.print(message)
]

func fill(mut buf: span[u8], own name: String) [   // parameter modes
    buf[0] = 1
]

func checked_div(a: i32, b: i32) -> i32 ! str [    // can fail with a `str`
    when (b == 0) [ fail "division by zero" ]
    return a / b
]

func area(w: f64, h: f64) -> f64
    require w >= 0.0 && h >= 0.0
    ensure result >= 0.0
= w * h

func rare() [
    io.print("rarely called")
] by cold
```

Ordered rules: the first true `when` gives the result, `else` the rest.

```vanta
func retry_delay(attempt: i32) -> i32
    when attempt >= 8: 2000
    when attempt > 0: attempt * 250
    else: 0
```

## Calls

```vanta
func move_to(x: i32, y: i32) -> i32 = x + y
func biggest[T: Ord](a: T, b: T) -> T [
    when (a > b) [ return a ]
    return b
]

func main() -> i32 [
    a = move_to(1, 2)
    b = move_to(x: 1, y: 2)          // named arguments
    c = move_to(1, y: 2)             // positional before named
    d = biggest(3, 7)                // generic arguments inferred
    e = biggest[f64](1.5, 0.5)       // explicit generic arguments
    return 0
]
```

## Structures

```vanta
use std.io

type Point [
    x: f64
    y: f64 = 0.0                       // default value

    func length() -> f64 = x * x + y * y          // read-only `self`, fields by name
    func shift(mut self, dx: f64) [ self.x += dx ]  // mutating method
    static func origin() -> Point = Point(x: 0.0)   // called as Point.origin()
]

type Account [
    owner: String
    balance: i64 = 0

    init(owner: str) [                 // custom initializer, called by Account(...)
        self.owner = String.from(owner)
    ]

    deinit [                           // runs when the value is dropped
        io.print("account closed")
    ]

    property cents: i64 [
        get = balance * 100
        set(v) [ self.balance = v / 100 ]
    ]
]

func main() -> i32 [
    mut p = Point(x: 3.0, y: 4.0)          // named fields
    q = Point(1.0, 2.0)                // all fields, in order
    r: Point = [5.0, 6.0]              // array literal when the type is known
    o = Point.origin()
    p.shift(1.0)
    mut acct = Account("ada")
    acct.cents = 500
    return 0
]
```

## Composition

```vanta
use std.io

type Position [
    x: f64 = 0.0
    y: f64 = 0.0
]

type Health [
    hp: i32 = 100
]

type Player with Position, Health [    // fields and methods of components are promoted
    name: str = "player"
]

func main() -> i32 [
    pl = Player(name: "ada", Position: Position(x: 2.0))
    io.print(pl.x)          // promoted field
    io.print(pl.Health.hp)  // the component itself
    return 0
]
```

## Enumerations

```vanta
enum Direction [
    North
    South
]

enum Status: u16 [          // explicit representation and values
    Ok = 200
    NotFound = 404
]

enum Shape [                // variants with payloads
    Circle(radius: f64)
    Rect(f64, f64)
    Empty
]

func main() -> i32 [
    d = Direction.North
    code = Status.NotFound as u16
    s = Shape.Rect(2.0, 3.0)
    c = Shape.Circle(radius: 1.0)
    return 0
]
```

## Interfaces and implementations

```vanta
use std.io

interface Named [
    func name() -> str
    func greet() [                      // default method
        io.print(self.name())
    ]
]

type Robot [
    serial: i32 = 1
]

impl Named for Robot [
    func name() -> str = "robot"
]

func show[T: Named](item: T) [ item.greet() ]    // static dispatch
func show_dyn(item: dyn[Named]) [ item.greet() ] // dynamic dispatch
```

## Generics

```vanta
type Stack[T: Copy, N: usize] [       // type and constant parameters
    items: T[N]
    count: usize = 0

    func push(mut self, v: T) [
        self.items[count] = v
        self.count += 1
    ]
]

type Wrapper[T] [
    value: T
]

interface Describe [
    func describe() -> str
]

impl[T] Describe for Wrapper[T] [
    func describe() -> str = "wrapper"
]

alias Pair[T] = T[2]

func main() -> i32 [
    mut s = Stack[i32, 8]()
    s.push(4)
    w = Wrapper(value: 2.5)           // T inferred from the field value
    p: Pair[i32] = [1, 2]
    return 0
]
```

## Control flow

```vanta
mut n = 7
when (n > 5) [
    io.print("big")
] else when (n > 2) [
    io.print("medium")
] else [
    io.print("small")
]

while (n > 0) [
    n -= 1
    when (n == 3) [ continue ]
    when (n == 1) [ break ]
]

each i in 0..3 [ io.print(i) ]          // 0, 1, 2
each i in 0..=3 [ io.print(i) ]         // 0, 1, 2, 3
mut xs = [10, 20, 30]
each x in xs [ io.print(x) ]
each i, x in xs [ io.print(i) ]         // index and value
each ref x in xs [ x += 1 ]             // by reference: x can be changed
each c in "héllo" [ io.print(c) ]       // characters of a str

defer io.print("runs when the block ends")
```

## Match

```vanta
func describe(n: i32) -> str = match n [
    0: "zero"
    1 | 2 | 3: "small"
    4..=9: "single digit"
    x when x < 0: "negative"
    else: "large"
]

enum Shape [
    Circle(radius: f64)
    Rect(w: f64, h: f64)
]

func area(s: Shape) -> f64 = match s [
    Circle(r): 3.14159 * r * r
    Rect(w, h): [
        a = w * h
        yield a                 // a block arm produces its value with `yield`
    ]
]
```

## Optionals and errors

```vanta
use std.io

func find(xs: span[i32], target: i32) -> usize? [
    each i, x in xs [
        when (x == target) [ return i ]
    ]
    return none
]

func parse_flag(text: str) -> bool ! str [
    when (text == "yes") [ return true ]
    when (text == "no") [ return false ]
    fail "expected yes or no"
]

func both(a: str, b: str) -> bool ! str [
    x = try parse_flag(a)         // returns the error to the caller
    y = try parse_flag(b)
    return x && y
]

func main() -> i32 [
    nums: i32[3] = [4, 8, 15]
    i = find(nums, 8) ?? 0         // default when none
    when (find(nums, 15) is some(at)) [ io.print(at) ]
    match parse_flag("maybe") [
        ok(v): io.print(v)
        err(e): io.print(e)
    ]
    missing: i32? = none
    io.print(missing.is_none())
    flag = ask parse_flag("maybe") else [ yield false ]   // handle the error here
    io.print(flag)
    return 0
]
```

## Regions

```vanta
func sum(values: span[f64]) -> f64 [
    region total [
        mut acc = 0.0
        each v in values [ acc += v ]
        yield acc
    ] -> result by [reduce, simd]
    return result
]
```

## Concurrency

```vanta
use std.io

func work(n: i64) -> i64 = n * n

func main() -> i32 [
    task a = spawn work(3)
    task b = spawn work(4)
    io.print(await a + await b)
    return 0
]
```

## Ownership keywords

```vanta
func consume(own s: String) [ ]

func bump(counter: i32) -> i32 [
    claim mut counter [          // makes `counter` a `mut` parameter
        counter += 1
    ]
    return counter
]

func main() -> i32 [
    s = String.from("x")
    consume(s)                   // `s` is moved; using it again is an error
    mut n = 1
    bump(n)                      // n is now 2
    xs = [1, 2, 3]
    r = ref xs[0]                // a read-only reference
    return 0
]
```

## Unsafe code and C interop

```vanta
extern "abs" func c_abs(x: i32) -> i32           // a C function
export "vanta_square" func square(x: i32) -> i32 = x * x   // callable from C

unsafe func store(p: ptr[i32], v: i32) [
    p[0] = v
]

func main() -> i32 [
    value = 0
    unsafe [
        store(addr(value), c_abs(-5))
    ]
    return value - 5
]
```

## Compile time

```vanta
const PAGE: usize = 4096

compile [
    assert PAGE % 512 == 0, "PAGE must be a multiple of 512"
    assert sizeof[u64] == 8
]

compile when (target.os == "windows") [
    const NEWLINE = "\r\n"
] else [
    const NEWLINE = "\n"
]
```

## Tests

```vanta
func double(x: i32) -> i32 = x * 2

test "double works" [
    assert double(2) == 4
    assert double(-1) == -2, "negative input"
]
```
