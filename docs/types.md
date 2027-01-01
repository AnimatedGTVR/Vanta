# Types

This page describes every built-in type in Vanta: its size, its C
equivalent, how literals get their type, which conversions are implicit, what
`as` does, and which operations are checked at run time.

Sizes are for the targets (x86_64 Linux and Windows; aarch64 Linux is
untested). All of them are 64-bit; `isize`, `usize` and pointers are 8 bytes.

## Primitive types

| Type | Size (bytes) | C type | Notes |
|---|---|---|---|
| `int` | 8 | `int64_t` | readable alias for `i64` (v0.30 preview) |
| `float` | 8 | `double` | readable alias for `f64` (v0.30 preview) |
| `string` | 16 | `vt_str` | read-only text view, alias for `str` (v0.30 preview) |
| `i8`, `i16`, `i32`, `i64` | 1, 2, 4, 8 | `int8_t` ... `int64_t` | two's complement |
| `u8`, `u16`, `u32`, `u64` | 1, 2, 4, 8 | `uint8_t` ... `uint64_t` | |
| `isize` | 8 | `intptr_t` | |
| `usize` | 8 | `size_t` | lengths and indexes |
| `f32` | 4 | `float` | IEEE 754 single |
| `f64` | 8 | `double` | IEEE 754 double |
| `bool` | 1 | `bool` | `true`, `false` |
| `char` | 4 | `uint32_t` | a Unicode scalar value (never a surrogate) |
| `str` | 16 | `vt_str` (pointer + length) | read-only UTF-8 text view |
| `void` | 0 | | "returns nothing" |
| `never` | 0 | | type of `panic(...)` and of functions that do not return |

The names of built-in types cannot be reused for your own types (V0503).

Use `int`, `float`, and `string` for ordinary signatures. Local variables can
still infer their types from expressions. Use `i32`, `u8`, `f32`, and the other
sized types when an ABI, file format, or range requires an exact width. `String`
remains the owned, growable text type; `string` is a view.

These sizes come from the compiler:

<!-- run -->
```vanta
use std.io

func show(name: str, n: usize) [
    io.write(name)
    io.write(" ")
    io.print(n)
]

func main() -> i32 [
    show("bool", sizeof[bool])
    show("char", sizeof[char])
    show("usize", sizeof[usize])
    show("str", sizeof[str])
    show("span[u8]", sizeof[span[u8]])
    show("i32?", sizeof[i32?])
    show("i64?", sizeof[i64?])
    show("String", sizeof[String])
    return 0
]
```

```text
bool 1
char 4
usize 8
str 16
span[u8] 16
i32? 8
i64? 16
String 24
```

## Literals

| Literal | Examples | Type without context |
|---|---|---|
| decimal integer | `42`, `1_000_000` | `i32`, or `i64` if the value does not fit in `i32` |
| hexadecimal, binary, octal | `0xFF`, `0b1010`, `0o17` | same rule |
| float | `1.5`, `2e10`, `1.5e-3` | `f64` |
| character | `'a'`, `'\n'`, `'\u{1F600}'` | `char` |
| string | `"text"` | `str` |
| boolean | `true`, `false` | `bool` |
| `none` / `null` | | needs a known optional or pointer type (V0226) |

A literal with a type context takes that type: in `x: u8 = 200` the literal
is a `u8`. A literal that does not fit the type is an error:

<!-- fails -->
```vanta
func main() -> i32 [
    small: u8 = 300  // error[V0227]
    return 0
]
```

```text
error[V0227]: literal 300 does not fit in `u8`
 --> example.va:2:17
  |
2 |     small: u8 = 300  // error[V0227]
  |                 ^^^ range is 0..=255
```

Literal suffixes such as `10u8` do not exist. Write `x: u8 = 10` or
`10 as u8`.

Escapes in character and string literals: `\n`, `\t`, `\r`, `\0`, `\\`,
`\"`, `\'`, `\{`, `\}`, `\xHH` (one byte, at most `\x7F` in a `char`) and
`\u{H...}` (a Unicode scalar value). String literals may span several lines;
the line breaks are part of the string.

## Implicit conversions

Vanta converts implicitly only when no information can be lost:

| From | To |
|---|---|
| a signed integer | a wider signed integer |
| an unsigned integer | a wider unsigned integer, or a wider signed integer |
| any integer type up to 32 bits | `isize` / `usize` (if the rule above allows it) |
| `f32` | `f64` |
| an integer or float literal | any type it fits in |
| `T` | `T?` (wrapped as a present value) |
| `T` | `T ! E` (as a success value) |

Everything else needs `as`:

<!-- fails -->
```vanta
func main() -> i32 [
    x: u64 = 5
    y: i64 = x  // error[V0204]
    return 0
]
```

```text
error[V0204]: incompatible types
 --> example.va:3:14
  |
3 |     y: i64 = x  // error[V0204]
  |              ^ expected i64, found u64
  |
  = help: convert explicitly: `value as i64`
```

Arithmetic operands must have the same type after these rules: `a + b` with
`a: i32` and `b: i64` widens `a`; with `a: i32` and `b: u32` it is an error.

## Explicit conversions with `as`

| Conversion | Behavior |
|---|---|
| integer to wider integer | exact |
| integer to narrower integer, or between signed and unsigned | checked at run time: panics with `integer conversion out of range` if the value does not fit |
| wrapping integer conversion | use `+%`-style arithmetic or mask first; there is no unchecked `as` |
| integer to float | rounds to nearest |
| float to integer | truncates toward zero; panics with `float to integer conversion out of range` for NaN or out-of-range values |
| `f64` to `f32` and back | IEEE rounding |
| `char` to integer | the code point (checked if the target is narrower than 32 bits) |
| integer to `char` | checked: panics if the value is not a Unicode scalar value |
| `bool` to integer | `0` or `1` |
| enum without payloads to integer | the variant's value |
| distinct type to its underlying type and back | exact |
| `ptr[T]` to `usize` | the address (safe) |
| `usize` to `ptr[T]`, `ptr[A]` to `ptr[B]` | needs `unsafe` |

Other conversions are rejected with V0222. An integer literal cast to `char`
(`65 as char`) is checked at compile time (V0227 if it is not a Unicode
scalar value); a variable is checked at run time.

<!-- run -->
```vanta
use std.io

func main() -> i32 [
    big: i64 = 300
    io.print(big as i16)
    io.print(-2.7 as i32)
    io.print('A' as u32)
    code: u32 = 0x1F600
    io.print(code as char)
    io.print(true as i32)
    io.print(big as f64 / 7.0)
    return 0
]
```

```text
300
-2
65
😀
1
42.857142857142854
```

A failed check:

<!-- run -->
```vanta
use std.io

func main() -> i32 [
    big: i64 = 300
    io.print(big as u8)
    return 0
]
```

```text
panic: integer conversion out of range
  at /path/to/main.va:5
```

## Integer arithmetic and overflow

| Operation | Behavior |
|---|---|
| `+ - *` and unary `-` | checked: panics with `integer overflow in addition` (or subtraction, ...) |
| `/` | truncates toward zero; panics on division by zero and on `MIN / -1` |
| `%` | sign follows the dividend; `MIN % -1` is `0`; panics on zero divisor |
| `+% -% *%` | wrap around modulo 2^N, never panic |
| `<< >>` | panics if the shift amount is negative or not less than the bit width; `>>` is arithmetic for signed types |
| `& | ^ ~` | bitwise |

These checks are present in every profile, including `--release`. A division
by a constant zero is a compile-time error (V0406).

<!-- run -->
```vanta
use std.io

func main() -> i32 [
    x: u8 = 250
    io.print(x +% 10)
    io.print(-7 / 2)
    io.print(-7 % 2)
    io.print(1 << 10)
    return 0
]
```

```text
4
-3
-1
1024
```

<!-- run -->
```vanta
use std.io

func main() -> i32 [
    x: u8 = 250
    io.print(x + 10)
    return 0
]
```

```text
panic: integer overflow in addition
  at /path/to/main.va:5
```

## Floating point

Float arithmetic follows IEEE 754 and never panics: division by zero gives an
infinity or NaN. `%` on floats is the C `fmod`. `io.print` prints the
shortest digits that read back as the same value, positionally for exponents
from -5 to 16 and in scientific notation otherwise:

<!-- run -->
```vanta
use std.io

func main() -> i32 [
    io.print(10.0)
    io.print(0.1 + 0.2)
    io.print(0.00001)
    io.print(1.5e301)
    x = 7.5
    io.print(x % 2.0)
    return 0
]
```

```text
10.0
0.30000000000000004
0.00001
1.5e301
1.5
```


## Booleans and comparisons

`&&` and `||` short-circuit. `== !=` work on integers, floats, `bool`, `char`,
`str`, pointers and enums without payloads. `< <= > >=` work on numbers,
`char` and `str` (byte-wise). Comparisons cannot be chained: `a < b < c` is
an error (V0102). In 0.2, `==` is not defined for structures, arrays or
optionals; use pattern matching or `is_none()` for optionals.

## Arrays

`T[N]` is a fixed-size array stored inline (the C type is a struct holding an
array, so arrays are copied or moved like any value). `N` must be a constant.

<!-- run -->
```vanta
use std.io

func main() -> i32 [
    mut primes: i32[4] = [2, 3, 5, 7]
    zeros = [0; 8]                 // eight zeros
    buf: u8[16]                    // declared without a value: zero-filled
    primes[0] = 1
    io.print(primes.len())
    io.print(zeros[7] + buf[15] as i32)
    io.print(primes[1..3].len())   // slicing gives a span
    return 0
]
```

```text
4
0
2
```

Indexing is bounds-checked. `[value; n]` needs a value that can be copied
(V0303).

## Spans

`span[T]` is a view of contiguous elements: a pointer and a length (16
bytes). Arrays convert to spans implicitly when passed to a `span[T]`
parameter. Slicing with `a..b`, `a..=b`, `..b` and `a..` makes a sub-span; the
range is checked.

<!-- run -->
```vanta
use std.io

func sum(xs: span[i64]) -> i64 [
    mut total: i64 = 0
    each x in xs [ total += x ]
    return total
]

func main() -> i32 [
    data: i64[5] = [1, 2, 3, 4, 5]
    io.print(sum(data))
    io.print(sum(data[1..4]))
    io.print(sum(data[..2]))
    return 0
]
```

```text
15
9
3
```

A span is a view: it borrows the memory it points to. See
[memory.md](memory.md) for what the compiler checks about views.

## Strings

| Type | What it is | Owns memory |
|---|---|---|
| `str` | UTF-8 view: pointer + length | no |
| `String` | growable UTF-8 buffer on the heap (from `std.core`) | yes, freed when dropped |

String literals are `str` values pointing to static data. `s.len()` is the
length in bytes. Indexing a `str` with a range slices it; the range must fall
on character boundaries (checked). `each c in s` iterates over `char` values.
`s.bytes()` gives a `span[u8]`.

`+` on `str` or `String` operands makes a new `String`. `+=` is not supported
on strings; use `push`.

<!-- run -->
```vanta
use std.io

func main() -> i32 [
    word = "héllo"
    io.print(word.len())
    io.print(word[0..3])
    mut count = 0
    each c in word [ count += 1 ]
    io.print(count)
    mut s = String.from("abc")
    s.push("def")
    joined = s + "!"
    io.print(joined.as_str())
    return 0
]
```

```text
6
hé
5
abcdef!
```

Formatting helpers (`concat`, `to_string`) and the `String` methods are listed
in [stdlib.md](stdlib.md).

## Optionals

`T?` holds a `T` or `none`. A `T` converts to `T?` implicitly. Optionals of
optionals (`T??`) are not allowed (V0201).

| Operation | Meaning |
|---|---|
| `x ?? d` | the value, or `d` if `x` is `none` |
| `x is some(v)` | test and bind |
| `match x [ some(v): ... none: ... ]` | exhaustive test |
| `x.is_some()`, `x.is_none()` | test |
| `x.unwrap()` | the value; panics if `none` |
| `try x` | in a function returning an optional, return `none` early |

`x == none` and `x != none` are the same as `x is none` and its negation;
comparing a non-optional value with `none` is an error (V0221).

Optionals are not compressed: `i32?` is 8 bytes and `ptr[u8]?` is 16 bytes
(the value plus a flag, padded).

## Results

`T ! E` is the return type of a function that returns `T` or fails with an
error value of type `E`. It is written only as a return type. Operations:
`try`, `fail`, `match` with `ok(v)` / `err(e)`, `is ok(v)` / `is err(e)`,
`.is_ok()`, `.is_err()` and `.unwrap()`. A call whose result is ignored is an
error (V0239). See the [reference](spec.md#errors).

## Pointers and references

| Type | Meaning | Safe to use |
|---|---|---|
| `ref[T]` | read-only reference to a place, made with `ref place` | yes; a view |
| `ptr[T]` | raw pointer, can be `null` | reading, writing and arithmetic need `unsafe` |

`addr(place)` returns a `ptr[T]` to a place. `p[i]` reads or writes through a
pointer (unsafe), `p.offset(n)` moves it (unsafe), `p.is_null()` tests it.

## Structures

`type Name [ fields ]` defines a structure. Layout rules:

* Components (`with A, B`) come first, in order.
* Other fields are reordered by decreasing alignment to reduce padding (ties
  keep declaration order). Do not rely on declaration order.
* `extern type Name [ ... ]` keeps declaration order and C alignment, for
  structures shared with C.

## Enumerations

| Kind | Representation |
|---|---|
| no payloads | an integer: `i32` by default, or the type given with `enum E: u8` |
| with payloads | tagged union: a tag (1 byte for up to 256 variants) and the largest payload |

Variants without payloads can be compared with `==` and cast to integers.

## Distinct types and aliases

`type Meters = distinct f64` makes a new type with the same representation as
`f64`. It does not convert implicitly in either direction; use `Meters(1.5)`
or `m as f64`. `alias Bytes = span[u8]` is just another name.

## Function types

`func(A, B) -> R` is a plain C function pointer (8 bytes). A named function
converts to it. There are no closures: functions cannot capture locals.
Generic functions must be given explicit arguments before they can be used as
values (V0214).

<!-- run -->
```vanta
use std.io

func twice(f: func(i32) -> i32, x: i32) -> i32 = f(f(x))
func inc(x: i32) -> i32 = x + 1

func main() -> i32 [
    io.print(twice(inc, 5))
    return 0
]
```

```text
7
```

A function value cannot be `null` outside `unsafe` code (V0803); null
function values exist for C callbacks.

## Generic types

Generic parameters are written in brackets: `type Stack[T, N: usize]`.
A parameter whose bound is an integer type, `bool` or `char` is a constant
parameter. Bounds list interfaces: `[T: Ord + Copy]`. Generics are
monomorphized: each distinct set of arguments produces its own C code.

Marker interfaces implemented by the compiler:

| Interface | Implemented by |
|---|---|
| `Copy` | types without cleanup (no `deinit`, no owning fields) |
| `Eq` | types that support `==` |
| `Ord` | types that support `<` |
| `Numeric`, `Integer`, `Float` | number types |
| `Send` | types that may be passed to `spawn` |

You cannot write `impl Copy for T` (V0513).

## Interfaces and `dyn[I]`

An interface lists methods. `impl I for T [ ... ]` implements it. A generic
parameter with an interface bound uses static dispatch. `dyn[I]` is a view
(data pointer + vtable pointer, 16 bytes) for dynamic dispatch; any value of a
type implementing `I` converts to it. Methods that take `own self` cannot be
called through `dyn` (V0237).

Interfaces used by the language:

| Interface | Used by |
|---|---|
| `Iterator[T]` with `next(mut self) -> T?` | `each x in value` |
| `AsSpan[T]` | `each` over a container |
| `Index[T]` with `index(self, i: usize) -> ref[T]` | `value[i]` on your types (read-only) |
| `Display` with `fmt(self, mut f: Formatter)` | formatting in the standard library |
| `AsStr` | types that can be viewed as `str` |

## Tasks

`task[T]` is the handle of a spawned task (see
[spec.md](spec.md#concurrency)). It owns a thread and is joined when dropped.
