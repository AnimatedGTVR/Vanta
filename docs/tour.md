# A tour of Vanta

This tour shows the parts of Vanta you will use every day, one small program
at a time. Every example on this page is a complete program: paste it into
`src/main.va` of a project (`vanta new hello`) and run `vanta run`. The
output is shown under each example.

You do not need to know Rust, C or C++. If you have used C#, Java, Python or
JavaScript, most of this will look familiar.

## 1. Hello, world

<!-- run -->
```vanta
use std.io

func main() -> i32 [
    io.print("Hello, world!")
    return 0
]
```

```text
Hello, world!
```

- `use std.io` brings in the input/output module, reachable as `io`.
- `func main() -> i32` is where the program starts. It returns a number to
  the operating system: `0` means "everything went fine".
- **Square brackets `[ ]` are blocks.** Where other languages use `{ }`,
  Vanta uses `[ ]`.
- There are no semicolons. A line break ends a statement.

## 2. Values and variables

<!-- run -->
```vanta
use std.io

func main() -> i32 [
    name = "Ada"
    year = 1843
    mut visits = 0
    visits += 1
    visits += 1

    io.write(name)
    io.write(" wrote the first program in ")
    io.print(year)
    io.write("visits: ")
    io.print(visits)
    return 0
]
```

```text
Ada wrote the first program in 1843
visits: 2
```

- `name = "Ada"` creates a variable. Vanta works out the type (`str`, text)
  by itself.
- **Variables do not change unless you say so.** `mut visits = 0` makes a
  variable that can change. If you forget `mut`, the compiler tells you
  where to add it.
- `io.print` prints a value and starts a new line; `io.write` does not start
  a new line.

You can write the type yourself when you want to:

<!-- run -->
```vanta
use std.io

func main() -> i32 [
    price: f64 = 4.5      // f64: a number with a fractional part
    count: i32 = 3        // i32: a whole number
    total = price * (count as f64)
    io.print(total)
    return 0
]
```

```text
13.5
```

Numbers never change type behind your back: to multiply a whole number by a
fractional one, convert it with `as`.

## 3. Functions

<!-- run -->
```vanta
use std.io

func square(n: i32) -> i32 [
    return n * n
]

// A short function can be written with `=`.
func double(n: i32) -> i32 = n * 2

func greet(name: str) [
    io.write("Hi, ")
    io.print(name)
]

func main() -> i32 [
    io.print(square(4))
    io.print(double(21))
    greet("Lin")
    return 0
]
```

```text
16
42
Hi, Lin
```

Parameters are written `name: type`, and the result type comes after `->`.
A function without `->` returns nothing.

## 4. Decisions

`when` is Vanta's `if`. The condition goes in parentheses:

<!-- run -->
```vanta
use std.io

func main() -> i32 [
    temperature = 31
    when (temperature > 30) [
        io.print("hot")
    ] else when (temperature > 15) [
        io.print("nice")
    ] else [
        io.print("cold")
    ]
    return 0
]
```

```text
hot
```

When a function only picks a result, write it as a list of **rules**. They
are checked from top to bottom, and the first one that is true wins:

<!-- run -->
```vanta
use std.io

func grade(score: i32) -> str
    when score >= 90: "A"
    when score >= 75: "B"
    when score >= 50: "C"
    else: "try again"

func main() -> i32 [
    io.print(grade(95))
    io.print(grade(80))
    io.print(grade(20))
    return 0
]
```

```text
A
B
try again
```

## 5. Loops

<!-- run -->
```vanta
use std.io

func main() -> i32 [
    // each ... in: go through a range or a collection
    each i in 1..=3 [
        io.print(i)
    ]

    scores = [12, 40, 7]
    mut total = 0
    each s in scores [
        total += s
    ]
    io.print(total)

    // while: repeat as long as the condition holds
    mut countdown = 3
    while (countdown > 0) [
        io.print(countdown)
        countdown -= 1
    ]
    io.print("lift off!")
    return 0
]
```

```text
1
2
3
59
3
2
1
lift off!
```

`1..=3` counts 1, 2 and 3; `1..3` stops before 3.

## 6. Lists and text

<!-- run -->
```vanta
use std.io
use std.collections [List]

func main() -> i32 [
    mut names = List[String]()
    names.push(String.from("Ada"))
    names.push(String.from("Grace"))
    names.push(String.from("Lin"))

    io.write("people: ")
    io.print(names.len())

    mut greeting = String.from("Hello")
    greeting.push(", ")
    greeting.push(names[1].as_str())
    io.print(greeting)
    return 0
]
```

```text
people: 3
Hello, Grace
```

- `List[String]` is a growable list of strings. Square brackets right after
  a name (no space) mean "of this type" or "item number": `List[String]`,
  `names[1]`.
- `"Ada"` is fixed text (`str`). `String` is text you can grow and change.
- Lists and strings free their memory by themselves when they are no longer
  used. There is no garbage collector and no `free` to forget.

## 7. Your own types

<!-- run -->
```vanta
use std.io

type Player [
    name: str
    hp: i32 = 100        // a default value

    func is_alive() -> bool = hp > 0

    func take_hit(mut self, damage: i32) [
        self.hp -= damage
    ]
]

func main() -> i32 [
    mut hero = Player(name: "Ada")
    hero.take_hit(30)
    io.print(hero.hp)
    io.print(hero.is_alive())
    return 0
]
```

```text
70
true
```

- `type Player [ ... ]` defines a structure with fields and methods.
- A method that changes the value takes `mut self`. Calling it needs a
  `mut` variable, so you can always see what may change.

**Enums** list the possible kinds of a value, and `match` handles each one:

<!-- run -->
```vanta
use std.io

enum Shape [
    Circle(radius: f64)
    Square(side: f64)
]

func area(s: Shape) -> f64 = match s [
    Circle(r): 3.14 * r * r
    Square(side): side * side
]

func main() -> i32 [
    io.print(area(Shape.Circle(radius: 1.0)))
    io.print(area(Shape.Square(side: 3.0)))
    return 0
]
```

```text
3.14
9.0
```

If you add a new kind of shape and forget to handle it, the program does not
compile.

## 8. Missing values and errors

Vanta has no `null`. A value that may be missing has a `?` type, and you
must check it before use:

<!-- run -->
```vanta
use std.io

func find(names: span[str], wanted: str) -> usize? [
    each i, name in names [
        when (name == wanted) [ return i ]
    ]
    return none
]

func main() -> i32 [
    team: str[3] = ["Ada", "Grace", "Lin"]
    when (find(team, "Lin") is some(at)) [
        io.print(at)
    ]
    io.print(find(team, "Bob") ?? 99)      // `??` gives a fallback
    return 0
]
```

```text
2
99
```

A function that can **fail** says so in its type: `-> i32 ! str` returns an
`i32`, or fails with a `str` message. You decide what happens on failure:

<!-- run -->
```vanta
use std.io

func parse_age(text: str) -> i32 ! str [
    when (text.len() == 0) [ fail "empty" ]
    mut n = 0
    each c in text [
        when (c < '0' || c > '9') [ fail "not a number" ]
        n = n * 10 + (c as i32 - '0' as i32)
    ]
    return n
]

func main() -> i32 [
    // ask ... else: handle the failure right here
    age = ask parse_age("4x2") else [
        io.write("could not read the age: ")
        io.print(error)
        yield 18
    ]
    io.print(age)

    // match: look at both outcomes
    match parse_age("42") [
        ok(n): io.print(n)
        err(e): io.print(e)
    ]
    return 0
]
```

```text
could not read the age: not a number
18
42
```

Inside a function that can fail too, `try parse_age(text)` passes the error
on to the caller. Ignoring an error by accident is a compile error.

## 9. Where to go next

- [Getting started](getting-started.md): projects, tests and the `vanta`
  command.
- [Examples](examples.md): ten complete programs, from a calculator to a
  multithreaded prime counter.
- [Syntax cheat sheet](syntax.md): every construct on one page.
- [Memory and ownership](memory.md): how Vanta frees memory without a
  garbage collector, and what it checks for you.
