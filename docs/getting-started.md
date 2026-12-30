# Getting started with Vanta

Vanta is a compiled systems language. The `vanta` tool checks your `.va`
source for type and ownership errors, translates it to C11, and calls a C
compiler (gcc or clang) to produce a native program. There is no garbage
collector and no runtime virtual machine.

This guide takes about 15 minutes. It assumes `vanta` is installed and on your
`PATH`; see [install.md](install.md) if it is not. You also need gcc or clang,
because Vanta 0.2 uses a C compiler as its backend.

## Create a project

```text
$ vanta new hello
 VANTA  v0.2.0  New project

     Created  application `hello` in hello/
              vanta.toml, vanta.lock, README.md, src/main.va, tests/main_test.va, examples/.gitkeep, assets/.gitkeep, .gitignore

              next: cd hello && vanta run
```

`vanta new` also runs `git init` in the new directory when git is installed.
The project contains:

| Path | Purpose |
|---|---|
| `vanta.toml` | package manifest: name, version, dependencies, build settings |
| `vanta.lock` | exact dependency versions; commit it |
| `src/main.va` | the program's entry module |
| `tests/main_test.va` | tests run by `vanta test` |
| `examples/`, `assets/` | empty folders for your own use |

`src/main.va`:

```vanta
module hello

use std.io

func main() -> i32 [
    io.print("Hello from hello!")
    return 0
]
```

Square brackets `[ ]` delimit blocks. There are no braces and no semicolons
at line ends. `main` returns the process exit status.

## Build and run

```text
$ cd hello
$ vanta run
 VANTA  v0.2.0

   Compiling  hello v0.1.0
   Resolving  dependencies
    Finished  debug [x86_64-linux] in 0.10s
              build/x86_64-linux/debug/hello (83.8 KiB)
     Running  build/x86_64-linux/debug/hello
Hello from hello!
```

Status lines go to standard error; your program's output goes to standard
output. Use `vanta build` to build without running and `vanta build --release`
for an optimized build. `vanta check` reports errors without producing a
binary and is the fastest way to check your code while editing.

You can also build a single file without a project: `vanta run file.va`.

## Test

```text
$ vanta test
 VANTA  v0.2.0

   Compiling  hello v0.1.0
   Resolving  dependencies
    Finished  debug [x86_64-linux] in 0.04s
              build/x86_64-linux/debug/hello-test (76.3 KiB)
     Running  1 test
   PASS   arithmetic works 0.2ms

  Result  1 passed, 0 failed in 0.2ms
```

Tests are `test "name" [ ... ]` blocks in `src/` or `tests/`. Each test runs
in its own process, so a test that panics does not stop the others.

## Format

```text
$ vanta fmt
   Formatted  0 of 2 files
```

`vanta fmt --check` changes nothing and exits with status 1 when a file is not
formatted. Use it in CI.

## A short tour

Each block below is a complete program or can be pasted into `main`.

### Values and variables

A name is declared the first time you assign to it. Its type comes from the
value. Add `: Type` to choose the type.

<!-- run -->
```vanta
use std.io

func main() -> i32 [
    mut count = 3              // i32
    ratio = 0.5            // f64
    big: i64 = 5_000_000_000
    name = "Vanta"         // str: a read-only view of text
    count = count + 1      // assignment: `count` already exists
    io.print(count)
    io.print(ratio * 2.0)
    io.print(big)
    io.print(name)
    return 0
]
```

```text
4
1.0
5000000000
Vanta
```

### Functions and control flow

Conditions of `when` (Vanta's `if`) and `while` go in parentheses.

<!-- run -->
```vanta
use std.io

func fizz(n: i32) -> str [
    when (n % 15 == 0) [
        return "FizzBuzz"
    ] else when (n % 3 == 0) [
        return "Fizz"
    ] else when (n % 5 == 0) [
        return "Buzz"
    ]
    return ""
]

func main() -> i32 [
    each i in 1..=15 [
        word = fizz(i)
        when (word.len() > 0) [ io.print(word) ]
    ]
    return 0
]
```

```text
Fizz
Buzz
Fizz
Fizz
Buzz
Fizz
FizzBuzz
```

### Types and methods

<!-- run -->
```vanta
use std.io

type Point [
    x: f64
    y: f64 = 0.0

    func dot(other: Point) -> f64 = x * other.x + y * other.y

    func scale(mut self, k: f64) [
        self.x *= k
        self.y *= k
    ]
]

func main() -> i32 [
    mut p = Point(x: 1.0, y: 2.0)
    p.scale(3.0)
    io.print(p.dot(Point(x: 1.0)))
    return 0
]
```

```text
3.0
```

Methods see their own fields by name. A method that changes `self` says so
with `mut self`.

### Enumerations and match

<!-- run -->
```vanta
use std.io

enum Shape [
    Circle(radius: f64)
    Rect(w: f64, h: f64)
]

func area(s: Shape) -> f64 = match s [
    Circle(r): 3.0 * r * r
    Rect(w, h): w * h
]

func main() -> i32 [
    io.print(area(Shape.Circle(2.0)))
    io.print(area(Shape.Rect(w: 2.0, h: 5.0)))
    return 0
]
```

```text
12.0
10.0
```

`match` must cover every variant; the compiler reports the missing ones.

### Errors and optionals

A function that can fail declares an error type after `!`. `try` passes an
error to the caller. `T?` is a value that may be `none`.

<!-- run -->
```vanta
use std.io

func safe_div(a: i32, b: i32) -> i32 ! str [
    when (b == 0) [ fail "division by zero" ]
    return a / b
]

func first_negative(xs: span[i32]) -> i32? [
    each x in xs [
        when (x < 0) [ return x ]
    ]
    return none
]

func main() -> i32 [
    match safe_div(10, 0) [
        ok(v): io.print(v)
        err(msg): io.print(msg)
    ]
    nums: i32[3] = [4, -2, 9]
    io.print(first_negative(nums) ?? 0)
    return 0
]
```

```text
division by zero
-2
```

### Ownership

Types that own a resource, such as `String`, are moved, not copied. The
compiler rejects use after a move. Parameters are read-only unless marked
`mut`; `own` takes ownership.

<!-- run -->
```vanta
use std.io

func shout(mut s: String) [
    s.push("!")
]

func consume(own s: String) [
    io.print(s.as_str())
]   // `s` is freed here

func main() -> i32 [
    mut greeting = String.from("hello")
    shout(greeting)
    consume(greeting)
    return 0
]
```

```text
hello!
```

Using `greeting` after `consume(greeting)` is a compile error:

<!-- fails -->
```vanta
use std.io

func consume(own s: String) [
    io.print(s.as_str())
]

func main() -> i32 [
    greeting = String.from("hello")
    consume(greeting)
    io.print(greeting.as_str())  // error[V0315]
    return 0
]
```

```text
error[V0315]: use of moved value `greeting`
  --> example.va:10:14
   |
 9 |     consume(greeting)
   |             -------- value moved here
10 |     io.print(greeting.as_str())  // error[V0315]
   |              ^^^^^^^^ used after move
   |
   = help: assign a new value to `greeting` before using it again, or pass it without moving if the callee only reads it
```

See [memory.md](memory.md) for the full rules and their limits.

### Runtime checks

Integer overflow, out-of-bounds indexing and division by zero stop the
program with a panic message and exit status 101, in debug and release builds.

<!-- run -->
```vanta
use std.io

func main() -> i32 [
    xs = [1, 2, 3]
    i = 3
    io.print(xs[i])
    return 0
]
```

```text
panic: index 3 is out of bounds for length 3
  at /path/to/main.va:6
```

## Next steps

| To learn about | Read |
|---|---|
| All syntax on one page | [syntax.md](syntax.md) |
| The full language rules | [spec.md](spec.md) |
| Numbers, strings, arrays, conversions | [types.md](types.md) |
| Ownership, borrowing, what is checked | [memory.md](memory.md) |
| Every command and `vanta.toml` key | [cli.md](cli.md) |
| The standard library | [stdlib.md](stdlib.md) |
| Complete example programs | [examples.md](examples.md) |
| Error codes | [diagnostics.md](diagnostics.md) |
| How the compiler works | [architecture.md](architecture.md) |
