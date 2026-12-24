# Memory and ownership

Vanta has no garbage collector. Every value has one owner. When the owner goes
out of scope the value is dropped: its `deinit` runs and the memory it owns is
freed. The compiler checks moves and borrows so that safe code does not use
freed memory in the cases described below. This page states exactly what is
checked, what is checked only at run time, and what is not checked in 0.1.

## Copy types and owning types

A type **needs drop** if it has a `deinit`, or contains a field, array element,
enum payload or component that needs drop. `String`, `List[T]`, `Map[K, V]`
and `task[T]` need drop. Integers, floats, `bool`, `char`, `str`, `span[T]`,
pointers and structures made only of those do not.

| Kind | Assignment and argument passing |
|---|---|
| does not need drop (`Copy`) | copies the bits; both copies stay usable |
| needs drop | moves when the destination takes ownership; the source becomes unusable |

## Drop order

Values are dropped at the end of the block that owns them:

* locals in reverse order of declaration;
* `defer` statements run in reverse order, interleaved with the drops of the
  locals declared before them (last in, first out);
* a structure: its `deinit` body first, then its fields in reverse
  declaration order, then its components in reverse order;
* an array: last element first;
* an `own` parameter: at the end of the called function, unless moved on.

This program shows the order:

<!-- run -->
```vanta
use std.io

type Noisy [
    name: str

    deinit [
        io.print(concat("drop ", name).as_str())
    ]
]

type Pair [
    first: Noisy
    second: Noisy
]

func consume(own n: Noisy) [
    io.print("consume")
]

func main() -> i32 [
    a = Noisy(name: "a")
    b = Noisy(name: "b")
    [
        c = Noisy(name: "c")
        io.print("inner block ends")
    ]
    consume(b)
    pair = Pair(first: Noisy(name: "p.first"), second: Noisy(name: "p.second"))
    defer io.print("deferred")
    io.print("main ends")
    return 0
]
```

```text
inner block ends
drop c
consume
drop b
main ends
deferred
drop p.second
drop p.first
drop a
```

Values are also dropped when they are overwritten (`s = String.from("new")`
drops the old string first) and on early `return`, `break` and `continue`.
A value moved on some paths only is tracked with a hidden drop flag, so it is
dropped exactly once.

## Moves

A value that needs drop is moved when it is:

* assigned to another variable or field,
* passed to an `own` parameter,
* returned,
* passed to `spawn`,
* taken out of an optional or result with `.unwrap()`.

The compiler tracks moves through every path of the function (`when`,
`match`, loops, `break`, early `return`) and rejects a use after a move:

<!-- fails -->
```vanta
use std.io

func keep(own s: String) [
    io.print(s.as_str())
]

func main() -> i32 [
    s = String.from("data")
    each i in 0..3 [
        keep(s)  // error[V0315]
    ]
    return 0
]
```

```text
error[V0315]: `s` is moved in an earlier iteration of the loop
  --> example.va:10:14
   |
10 |         keep(s)  // error[V0315]
   |              ^ used after move
   |
   = help: assign a new value to `s` before using it again, or pass it without moving if the callee only reads it
```

Assigning a new value makes the variable usable again.

You cannot move a value out of a field, an array element or a reference,
because that would leave a hole the owner would later drop:

<!-- fails -->
```vanta
type Box [
    label: String
]

func main() -> i32 [
    b = Box(label: String.from("x"))
    s = b.label  // error[V0305]
    return 0
]
```

```text
error[V0305]: cannot move a `String` out of a field, element or reference
 --> example.va:7:9
  |
7 |     s = b.label  // error[V0305]
  |         ^^^^^^^ would leave a hole
  |
  = help: move the whole value, or use `memory.replace(place, new_value)` to take it out
```

`memory.replace(place, new_value)` and `memory.swap(a, b)` from `std.memory`
take a value out by putting another in its place.

### Pattern bindings borrow

Bindings in `match` arms and `is` patterns refer to the matched value; they do
not move out of it. In 0.1 this means you cannot move an owned payload out
with a pattern:

<!-- fails -->
```vanta
use std.io

func make() -> String ! str [
    return String.from("made")
]

func keep(own s: String) [
    io.print(s.as_str())
]

func main() -> i32 [
    match make() [
        ok(v): keep(v)  // error[V0305]
        err(e): io.print(e)
    ]
    return 0
]
```

```text
error[V0305]: cannot move a `String` out of a field, element or reference
  --> example.va:13:21
   |
13 |         ok(v): keep(v)  // error[V0305]
   |                     ^ would leave a hole
   |
   = help: move the whole value, or use `memory.replace(place, new_value)` to take it out
```

Store the result first, check it, then move the payload out with `unwrap()`
(or use `??` for optionals):

<!-- run -->
```vanta
use std.io

func make() -> String ! str [
    return String.from("made")
]

func keep(own s: String) [
    io.print(s.as_str())
]

func main() -> i32 [
    r = make()
    when (r.is_ok()) [
        keep(r.unwrap())
    ]
    return 0
]
```

```text
made
```

### `each` over owning elements

`each x in items` copies each element, so it works only for elements that do
not need drop. For owning elements use `each ref x in items`, which binds a
reference (V0303 otherwise). The references are writable when the collection
is (a local or a `mut` parameter) and read-only otherwise.

## Parameter modes

| Mode | Syntax | The function may | The caller passes |
|---|---|---|---|
| read-only (default) | `p: T` | read `p` | any expression |
| mutable | `mut p: T` | read and change `p`; the caller sees the change | a variable, field or element (V0306) |
| owned | `own p: T` | anything, including moving `p` away | a value, which is moved |

The same modes apply to `self` in methods: `func f()` reads, `func f(mut self)`
mutates, `func f(own self)` consumes.

A read-only parameter cannot be changed:

<!-- fails -->
```vanta
func grow(s: String) [
    s.push("!")  // error[V0308]
]
```

```text
error[V0308]: cannot call a mutating method on parameter `s`: parameters are read-only
 --> example.va:2:5
  |
2 |     s.push("!")  // error[V0308]
  |     ^^^^^^^^^^^ read-only parameter
  |
  = help: claim it for the change: `claim mut s [ ... ]`, or declare `mut s`
```

A value passed as `mut` cannot be used by another argument of the same call:

<!-- fails -->
```vanta
func append(mut dst: String, src: str) [
    dst.push(src)
]

func main() -> i32 [
    s = String.from("ab")
    append(s, s.as_str())  // error[V0307]
    return 0
]
```

```text
error[V0307]: `s` is passed as `mut` and also used in another argument
 --> example.va:7:15
  |
7 |     append(s, s.as_str())  // error[V0307]
  |            - mutable borrow here
  |               ^^^^^^^^^^ overlapping access
  |
  = help: a value borrowed mutably must not be accessed any other way during the call
```

### `claim`

`claim mut p [ ... ]` marks the code that changes a parameter. A function
whose body claims `p` mutably has a `mut p` parameter, and its callers must
pass a place. `claim p [ ... ]` (without `mut`) only documents a read.

<!-- run -->
```vanta
use std.io

func bump(counter: i32) -> i32 [
    claim mut counter [
        counter += 1
    ]
    return counter
]

func main() -> i32 [
    n = 1
    bump(n)
    io.print(n)
    return 0
]
```

```text
2
```

## Views

A **view** is a value that points into memory owned by something else:
`str`, `span[T]`, `ref[T]`, `dyn[I]`, and arrays, optionals and structures
that contain one. Views are not owners; they are tracked lexically:

| Rule | Code |
|---|---|
| a view cannot outlive the value it borrows from | V0302 |
| a function can return a view only of its parameters or of static data | V0302 |
| the source cannot be moved, reassigned or changed while a view of it exists in the same scope | V0309 |
| `ref[T]` cannot be stored in a field; views cannot be global variables (except `str`) or error types (except `str`) | V0301 |
| `ref place` needs a place, not a temporary | V0304 |

A borrow ends at the end of the block where the view is declared.

<!-- fails -->
```vanta
func make() -> str [
    s = String.from("temporary")
    return s.as_str()  // error[V0302]
]
```

```text
error[V0302]: returns a view of local variable `s`, which is dropped when the function returns
 --> example.va:3:12
  |
3 |     return s.as_str()  // error[V0302]
  |            ^^^^^^^^^^ would dangle
  |
  = help: return an owned value (such as `String`) instead, or view data passed in by the caller
```

<!-- fails -->
```vanta
func main() -> i32 [
    view: str = ""
    [
        s = String.from("inner")
        view = s.as_str()  // error[V0302]
    ]
    return 0
]
```

```text
error[V0302]: `s` does not live long enough to be viewed by `view`
 --> example.va:5:16
  |
5 |         view = s.as_str()  // error[V0302]
  |                ^^^^^^^^^^ `s` is dropped before `view`
  |
  = help: declare the viewed value in the same block as the view, or copy the data
```

<!-- fails -->
```vanta
func main() -> i32 [
    s = String.from("abc")
    v = s.as_str()
    t = s  // error[V0309]
    return 0
]
```

```text
error[V0309]: cannot move `s` while it is borrowed by a view
 --> example.va:4:9
  |
3 |     v = s.as_str()
  |     - borrowed by a view here
4 |     t = s  // error[V0309]
  |         ^ `s` is in use
  |
  = help: finish using the borrow first; borrows end at the end of their block
```

Structures may contain `str` and `span[T]` fields. Such a structure is itself
a view and follows the same rules: it can be returned only if its views point
into parameters or static data.

String literals are static data, so returning a literal as `str` is always
allowed.

## Regions

A `region` block runs a computation with its own scope. It may read outer
locals but may not write them unless it holds `claim mut` for them (V0613),
and it may not `return`, `fail` or `try` out of the region (V0605). Its
result leaves through `yield`. See [spec.md](spec.md#regions-and-tactics).

## The safe/unsafe boundary

Operations the compiler cannot check need an `unsafe [ ... ]` block or must be
inside an `unsafe func`:

| Operation | Code |
|---|---|
| calling an `extern` (C) function | V0804 |
| calling an `unsafe func` | V0804 |
| reading or writing a mutable global `var` | V0802 |
| reading or writing through `ptr[T]`, `ptr.offset(n)` | V0803 |
| casting integers to pointers or between pointer types | V0803 |
| `raw_span`, `raw_str`, `volatile_load`, `volatile_store` | V0803 |
| `std.memory.alloc`, `free`, `copy` (they are `unsafe func`) | V0804 |

Taking an address with `addr(place)` and comparing pointers are safe. Inside
`unsafe`, you are responsible for validity, alignment, lifetime and
synchronization. The `allocator` example puts all unsafe code inside one type
whose public methods are safe ([examples.md](examples.md)).

## Allocation

Vanta allocates heap memory only when you ask for it: `String`, the
collections in `std.collections`, `std.memory.alloc`, `+` on strings, and
`spawn` (thread stacks). All of these call the C allocator through the
runtime (`vt_alloc`, `vt_free`); there is no garbage collector and no
reference counting. An allocation failure panics with `out of memory`.

In a `freestanding` build the runtime is not linked. String concatenation
with `+` (V0220), `spawn` and `parallel` (V0701) are rejected, but other
code that allocates, such as `String.from`, still compiles: the object file
then has undefined references to `vt_alloc`, `vt_realloc`, `vt_free` and
`vt_copy`, which the host program must provide.

## What is checked, and when

| Property | Compile time | Run time (debug) | Run time (release) |
|---|---|---|---|
| type errors, missing match cases | yes | | |
| use after move, double drop | yes (see limits) | | |
| view outlives its source | yes, lexical | | |
| writes through read-only parameters | yes | | |
| overlapping `mut` arguments | yes | | |
| uninitialized locals | yes (V0317) | | |
| array and span bounds | | panics | panics |
| integer overflow, shifts, division by zero | constant expressions | panics | panics |
| narrowing `as`, float to int, int to `char` | | panics | panics |
| `str` slices on character boundaries | | panics | panics |
| `require` / `ensure` contracts | | panics | not checked |
| `assert` in functions | | panics | panics |
| static `assert` | yes | | |
| anything inside `unsafe` | no | no | no |

The release profile turns off contracts only (`contracts = false`); a custom
profile can turn them back on.

## What Vanta does not guarantee in 0.1

The checks above are real, but the model is smaller than a full lifetime
system, and the 0.1 compiler has known holes. Do not treat Vanta 0.1 as
memory-safe in the way a language with a verified borrow checker is.

Design limits:

* **No data-race freedom proof for raw pointers.** Tasks cannot receive
  `mut` arguments and raw pointers passed to `spawn` need `unsafe`, but
  nothing stops two tasks from writing through the same pointer, a mutable
  global, or memory reached through an `extern` call. `std.sync.Mutex` does
  not own the data it protects.
* **Views are second-class and lexical.** There are no lifetime parameters. A
  view's validity is checked against the block where it is declared, not
  across function boundaries beyond "returned views come from parameters".
* **Everything inside `unsafe`** is unchecked, including storing a view of a
  local in a global `var str`.
* **Contracts are off in release builds** by default.
* **Leaks are possible.** Nothing prevents building a structure that is never
  dropped (for example through raw pointers).

Known compiler bugs in 0.1 that break the guarantees in safe code:

* A value moved before `continue` is not marked as moved, so later loop
  iterations or code after the loop can use freed memory.
* A view type can be used as the element type of a standard collection (for
  example `List[str]`), and a view of a local stored in it is not tied to that
  local. Reading it after the local is dropped reads freed memory.
* A `region ... by parallel` whose loop updates a local declared in the
  region, without `reduce`, is accepted and races.
* A function-typed variable can be set to `null` and called from safe code;
  the call crashes.
* `ensure` is not checked for a `return` inside a `match` arm block.

Until these are fixed, review loops with `continue`, collections of views and
parallel regions by hand.
