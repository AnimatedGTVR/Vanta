# Coming from another language

This page puts Vanta next to the languages you may already know: C#, Lua,
C, C++, Rust, Go, Zig, Odin, Java, Python and JavaScript. Every section
shows **the same small program**, then what maps to what, and what is likely
to surprise you.

The program adds up the numbers in a list of text values, and skips (and
reports) the ones that are not numbers. It needs a function that can fail,
error handling, a loop and a variable that changes. Every version on this
page was compiled and run, and prints:

```text
skipping oops
total 49
```

## The Vanta version

<!-- run -->
```vanta
use std.io
use std.strings

func total(inputs: span[str]) -> i64 [
    mut sum: i64 = 0
    each text in inputs [
        n = ask strings.parse_int(text) else [
            io.write("skipping ")
            io.print(text)
            continue
        ]
        sum += n
    ]
    return sum
]

func main() -> i32 [
    inputs: str[4] = ["12", "7", "oops", "30"]
    sum = total(inputs)
    io.write("total ")
    io.print(sum)
    return 0
]
```

```text
skipping oops
total 49
```

- `strings.parse_int` returns `i64 ! ParseError`: a number, **or** an
  error. You cannot use the number without deciding what happens on error.
- `ask ... else [ ... ]` handles the error on the spot. Here it skips to the
  next item with `continue`.
- `mut sum` changes; `n` and `inputs` do not.
- `span[str]` is a read-only view of the caller's array: nothing is copied.

## Vanta at a glance

| You want | Vanta |
|---|---|
| a block | `[ ... ]` (not `{ ... }`) |
| a variable | `x = 5` (cannot change) or `mut x = 5` |
| a typed variable | `x: i64 = 5` |
| if / else | `when (cond) [ ... ] else [ ... ]` |
| for each | `each x in xs [ ... ]`, `each i in 0..10 [ ... ]` |
| while | `while (cond) [ ... ]` |
| a function | `func add(a: i32, b: i32) -> i32 [ return a + b ]` |
| a struct or class | `type Point [ x: f64, y: f64 ]` with methods inside |
| an enum or tagged union | `enum Shape [ Circle(r: f64), Square(side: f64) ]` |
| switch | `match value [ 1: ..., else: ... ]` |
| null | none: `T?` is "a `T` or `none`" |
| exceptions | none: `-> T ! E` returns a `T` or fails with an `E` |
| a growable array | `List[T]` from `std.collections` |
| a hash map | `Map[K, V]` from `std.collections` |
| text | `str` (a view) and `String` (owned, growable) |
| generics | `func biggest[T: Ord](a: T, b: T) -> T` |
| interfaces | `interface Named [ ... ]` and `impl Named for Robot [ ... ]` |
| freeing memory | automatic, when the owner goes out of scope |
| threads | `spawn` and `await` |
| calling C | `extern func` |

---

## From C#

```csharp
using System;

class Program
{
    static long Total(string[] inputs)
    {
        long sum = 0;
        foreach (var text in inputs)
        {
            if (!long.TryParse(text, out var n))
            {
                Console.WriteLine($"skipping {text}");
                continue;
            }
            sum += n;
        }
        return sum;
    }

    static void Main()
    {
        string[] inputs = { "12", "7", "oops", "30" };
        long sum = Total(inputs);
        Console.WriteLine($"total {sum}");
    }
}
```

| C# | Vanta |
|---|---|
| `var x = 5;` | `x = 5` (and it cannot change) |
| `var x = 5;` that you change later | `mut x = 5` |
| `class` / `struct` | `type`, which is always a value type, like a `struct` |
| inheritance | composition: `type Player with Position, Health [ ... ]` |
| `interface` + `: IName` | `interface` + `impl Name for Type [ ... ]` |
| `string?`, `null` | `str?`, `none`; `??` works the same |
| `try` / `catch` / `throw` | `-> T ! E`, `fail`, `try`, `ask ... else`, `match` |
| `List<T>`, `Dictionary<K, V>` | `List[T]`, `Map[K, V]` |
| `foreach (var x in xs)` | `each x in xs` |
| `using (...)` / `Dispose` | automatic: values are freed when their owner goes away; `deinit` and `defer` for cleanup |
| `$"total {sum}"` | no string interpolation yet: `io.write("total ")` then `io.print(sum)` |

What will feel different:

- **No garbage collector.** Lists, strings and other owned values are freed
  at the end of their scope. Passing one to an `own` parameter or storing it
  elsewhere *moves* it, and the old variable can no longer be used. The
  compiler tells you when that happens.
- **No `null` and no exceptions.** A function that can fail says so in its
  type, and the caller must handle it; forgetting is a compile error.
- **Types are values**, like C# `struct`s. There are no references to
  objects on a heap unless you use a `List`, `String`, `Map` or a pointer.
- Parameters are read-only by default; write `mut` on a parameter to let the
  function change the caller's value (like `ref`).
- Coming from Unity: `Update()`-style game loops are ordinary `while` loops,
  and there is no engine. Vanta is for the engine underneath.

## From Lua

```lua
local function total(inputs)
  local sum = 0
  for _, text in ipairs(inputs) do
    local n = tonumber(text)
    if n == nil then
      print("skipping " .. text)
    else
      sum = sum + n
    end
  end
  return sum
end

local inputs = { "12", "7", "oops", "30" }
local sum = total(inputs)
print("total " .. sum)
```

| Lua | Vanta |
|---|---|
| `local x = 5` | `x = 5`, or `mut x = 5` to change it later |
| `function f(a) ... end` | `func f(a: i32) -> i32 [ ... ]`: parameters have types |
| `if ... then ... elseif ... end` | `when (...) [ ... ] else when (...) [ ... ]` |
| `for i = 1, 10 do` | `each i in 1..=10 [ ... ]` |
| `for _, v in ipairs(t)` | `each v in list [ ... ]` |
| tables as arrays | `List[T]` or fixed arrays `T[N]`, **counted from 0** |
| tables as dictionaries | `Map[K, V]` |
| tables as objects + metatables | `type` with fields and methods |
| `nil` | `T?` and `none` |
| `pcall` / `error` | `-> T ! E`, `fail`, `try`, `ask ... else` |
| `..` for joining text | `String` with `push`, or `strings.join` |
| `~=` | `!=` |

What will feel different:

- **Vanta is compiled and typed.** Mistakes like calling a missing method or
  adding text to a number are found before the program runs. Most local
  variables still need no type written out.
- **Indexes start at 0**, and reading past the end stops the program with a
  clear message instead of returning `nil`.
- A variable has one type forever. A list holds one type of value.
- There is no interpreter: `vanta run` compiles to a native program first.
  Compiled code is usually much faster than interpreted Lua.

## From C

```c
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>

/* Returns 0 and sets *out on success, -1 on failure. */
static int parse_int(const char *text, long *out) {
    char *end;
    errno = 0;
    long n = strtol(text, &end, 10);
    if (end == text || *end != '\0' || errno != 0) return -1;
    *out = n;
    return 0;
}

static long total(const char **inputs, size_t count) {
    long sum = 0;
    for (size_t i = 0; i < count; i++) {
        long n;
        if (parse_int(inputs[i], &n) != 0) {
            printf("skipping %s\n", inputs[i]);
            continue;
        }
        sum += n;
    }
    return sum;
}

int main(void) {
    const char *inputs[] = {"12", "7", "oops", "30"};
    long sum = total(inputs, 4);
    printf("total %ld\n", sum);
    return 0;
}
```

| C | Vanta |
|---|---|
| `{ }` blocks | `[ ]` blocks |
| `long x = 0;` | `x: i64 = 0` (`mut` if it changes) |
| `const char *` + length | `str` and `span[T]`, which carry their length |
| `malloc` / `free` | `List`, `String`, `Buffer`, freed automatically; `memory.alloc`/`free` in `unsafe` |
| error codes and out-parameters | `-> T ! E` |
| `NULL` pointers | `T?` for "maybe missing"; raw `ptr[T]` only in `unsafe` |
| `struct` + functions taking `struct *` | `type` with methods |
| `#include` | `use` (modules, no header files) |
| `#ifdef` | `compile when (...) [ ... ]` |
| `switch` | `match`, which must cover every case |

What will feel different:

- **Vanta compiles to C** and uses your GCC or Clang, so the generated code
  performs like C. You can read it (`vanta build --emit-c`), and calling C
  libraries takes one `extern func` line.
- **Safety checks are on.** Array indexes are bounds-checked and integer
  overflow stops the program, in release builds too. Use the wrapping
  operators `+%`, `-%`, `*%` where you want C's behaviour.
- Use-after-free, double free and returning a pointer to a local are compile
  errors outside `unsafe` blocks.
- No implicit conversions between number types: use `as`.

## From C++

```cpp
#include <charconv>
#include <iostream>
#include <optional>
#include <string_view>
#include <vector>

std::optional<long> parse_int(std::string_view text) {
    long n = 0;
    auto [end, err] = std::from_chars(text.data(), text.data() + text.size(), n);
    if (err != std::errc{} || end != text.data() + text.size()) return std::nullopt;
    return n;
}

long total(const std::vector<std::string_view>& inputs) {
    long sum = 0;
    for (auto text : inputs) {
        auto n = parse_int(text);
        if (!n) {
            std::cout << "skipping " << text << "\n";
            continue;
        }
        sum += *n;
    }
    return sum;
}

int main() {
    std::vector<std::string_view> inputs = {"12", "7", "oops", "30"};
    long sum = total(inputs);
    std::cout << "total " << sum << "\n";
}
```

| C++ | Vanta |
|---|---|
| `std::vector<T>`, `std::unordered_map<K, V>` | `List[T]`, `Map[K, V]` |
| `std::string`, `std::string_view` | `String`, `str` |
| `std::span<T>` | `span[T]` |
| `std::optional<T>` | `T?` |
| `std::expected<T, E>`, exceptions | `T ! E` |
| RAII destructors | `deinit`, run when the owner goes away |
| `std::move` | moving is automatic, and using a moved-from value is a compile error |
| `const T&` parameter | the default: parameters are read-only views |
| `T&` parameter | `mut` parameter |
| templates + concepts | generics with interface bounds: `[T: Ord]` |
| virtual functions | `dyn[Interface]` |

What will feel different:

- **The compiler checks lifetimes.** A view (`str`, `span`) cannot outlive
  what it points into, and a list cannot be changed while you iterate over
  it. No dangling `string_view`s, no iterator invalidation.
- No classes or inheritance: `type`, `init` and composition with `with`
  instead.
- One build tool (`vanta`) with packages, tests and formatting included.

## From Rust

```rust
fn total(inputs: &[&str]) -> i64 {
    let mut sum = 0;
    for text in inputs {
        let n: i64 = match text.parse() {
            Ok(n) => n,
            Err(_) => {
                println!("skipping {text}");
                continue;
            }
        };
        sum += n;
    }
    sum
}

fn main() {
    let inputs = ["12", "7", "oops", "30"];
    let sum = total(&inputs);
    println!("total {sum}");
}
```

| Rust | Vanta |
|---|---|
| `let x = 5;` / `let mut x = 5;` | `x = 5` / `mut x = 5` |
| `Option<T>` | `T?` |
| `Result<T, E>` | `T ! E` (return types only) |
| `?` | `try` |
| `let ... else { ... }` / `match` on `Err` | `ask ... else [ ... ]` |
| `&T` / `&mut T` parameters | default parameter / `mut` parameter |
| `T` by value (move) | `own` parameter |
| `&str`, `String`, `&[T]`, `Vec<T>` | `str`, `String`, `span[T]`, `List[T]` |
| `impl Trait for T` | `impl Interface for T` |
| `dyn Trait` | `dyn[Interface]` |
| `Drop` | `deinit` |
| `unsafe { }` | `unsafe [ ]` |
| `cargo` | `vanta`: build, run, test, fmt, doc, packages |

What will feel different:

- **No lifetime annotations.** Vanta's borrow checking is simpler and more
  local: a function may return a view only into its parameters. Some
  programs Rust accepts are rejected, and none of them need `'a`.
- No shadowing: `x = 1` and then a new `x` in an inner block is an error.
- Integer overflow is checked in **release** builds too.
- No closures yet, and no macros.
- Vanta compiles to C, so it builds wherever GCC or Clang does, and binaries
  are small.

## From Go

```go
package main

import (
	"fmt"
	"strconv"
)

func total(inputs []string) int64 {
	var sum int64
	for _, text := range inputs {
		n, err := strconv.ParseInt(text, 10, 64)
		if err != nil {
			fmt.Println("skipping", text)
			continue
		}
		sum += n
	}
	return sum
}

func main() {
	inputs := []string{"12", "7", "oops", "30"}
	sum := total(inputs)
	fmt.Println("total", sum)
}
```

| Go | Vanta |
|---|---|
| `x := 5` | `x = 5` (or `mut x = 5`) |
| `func f() (int64, error)` | `func f() -> i64 ! E` |
| `if err != nil { return err }` | `try` |
| `if err != nil { ... }` handled locally | `ask ... else [ ... ]` |
| `nil` | `T?` and `none` |
| slices | `span[T]` (views) and `List[T]` (growable) |
| `map[K]V` | `Map[K, V]` |
| `struct` + methods | `type` with methods inside |
| interfaces (implicit) | interfaces (explicit `impl`) |
| `go f()` | `task t = spawn f()`, then `await t` |
| `defer` | `defer` |

What will feel different:

- **No garbage collector**: memory is freed when its owner goes away, so
  there are no GC pauses and no runtime in the binary.
- You cannot forget to check an error: the value is only available after
  handling it.
- Generics have bounds like `[T: Ord]`, and enums can carry data.
- Tasks cannot share a variable mutably; the compiler rejects data races on
  locals instead of finding them at run time.

## From Zig

```zig
const std = @import("std");

fn total(inputs: []const []const u8) i64 {
    var sum: i64 = 0;
    for (inputs) |text| {
        const n = std.fmt.parseInt(i64, text, 10) catch {
            std.debug.print("skipping {s}\n", .{text});
            continue;
        };
        sum += n;
    }
    return sum;
}

pub fn main() void {
    const inputs = [_][]const u8{ "12", "7", "oops", "30" };
    const sum = total(&inputs);
    std.debug.print("total {d}\n", .{sum});
}
```

| Zig | Vanta |
|---|---|
| `const x = 5;` / `var x: i64 = 5;` | `x = 5` / `mut x: i64 = 5` |
| `!T`, `error{...}` | `T ! E`, where `E` is an error type you choose, usually an enum |
| `try` | `try` |
| `catch { ... }` | `ask ... else [ ... ]` |
| `?T`, `null`, `orelse` | `T?`, `none`, `??` |
| `[]const u8` | `str` or `span[u8]` |
| `std.ArrayList(T)` | `List[T]` |
| `defer` / `errdefer` | `defer` |
| `comptime` | `compile` blocks and `const` (more limited) |
| allocators passed explicitly | owned values free themselves; raw allocation in `unsafe` |

What will feel different:

- **Ownership is checked.** Zig trusts you to free memory once; Vanta frees
  it for you and rejects use-after-free at compile time.
- Vanta has interfaces and generics with bounds instead of `anytype` and
  `comptime` duck typing.
- Zig's `comptime` is far more powerful today; calling functions at compile
  time is planned for Vanta but not available yet.
- Both are good at talking to C; Vanta does it by generating C.

## From Odin

```odin
package main

import "core:fmt"
import "core:strconv"

total :: proc(inputs: []string) -> i64 {
	sum: i64 = 0
	for text in inputs {
		n, ok := strconv.parse_i64(text)
		if !ok {
			fmt.println("skipping", text)
			continue
		}
		sum += n
	}
	return sum
}

main :: proc() {
	inputs := []string{"12", "7", "oops", "30"}
	sum := total(inputs)
	fmt.println("total", sum)
}
```

| Odin | Vanta |
|---|---|
| `x := 5` | `x = 5` (or `mut x = 5`) |
| `name :: proc(...) -> T` | `func name(...) -> T [ ... ]` |
| multiple returns `(T, bool)` | `T?` or `T ! E` |
| `or_return` | `try` |
| `[]T`, `[dynamic]T`, `map[K]V` | `span[T]`, `List[T]`, `Map[K, V]` |
| `string` | `str` / `String` |
| `union` | `enum` with payloads, checked by `match` |
| `using` | `with` composition |
| `defer` | `defer` |
| `context.allocator`, `delete` | automatic freeing of owned values |

What will feel different:

- Odin leaves memory management to you, with allocators; Vanta tracks
  ownership and frees automatically, so forgetting `delete` is impossible.
- Vanta has methods, interfaces and generic bounds; Odin has procedures,
  procedure groups and parametric polymorphism.
- Both like data-oriented code: see `region` and its tactics in the
  [language reference](spec.md#regions-and-tactics).

## From Java

```java
public class Total {
    static long total(String[] inputs) {
        long sum = 0;
        for (String text : inputs) {
            long n;
            try {
                n = Long.parseLong(text);
            } catch (NumberFormatException e) {
                System.out.println("skipping " + text);
                continue;
            }
            sum += n;
        }
        return sum;
    }

    public static void main(String[] args) {
        String[] inputs = {"12", "7", "oops", "30"};
        long sum = total(inputs);
        System.out.println("total " + sum);
    }
}
```

| Java | Vanta |
|---|---|
| `class` | `type` (a value, not a reference) |
| `extends` | `with` composition |
| `interface` / `implements` | `interface` / `impl ... for ...` |
| `final long x = 5;` | `x = 5`: final is the default |
| `null`, `Optional<T>` | `T?` |
| checked exceptions | `T ! E`, in the return type |
| `ArrayList<T>`, `HashMap<K, V>` | `List[T]`, `Map[K, V]` |
| `try (...)` resources | automatic cleanup with `deinit` and `defer` |

What will feel different: no JVM, no garbage collector and no warm-up. A
Vanta program is a small native executable that starts quickly.

## From Python

```python
def total(inputs: list[str]) -> int:
    result = 0
    for text in inputs:
        try:
            n = int(text)
        except ValueError:
            print("skipping", text)
            continue
        result += n
    return result


inputs = ["12", "7", "oops", "30"]
print("total", total(inputs))
```

| Python | Vanta |
|---|---|
| `x = 5` | `x = 5`, the same! Add `mut` if it changes later |
| indentation blocks | `[ ]` blocks; indentation does not matter |
| `def f(a: int) -> int:` | `func f(a: i64) -> i64 [ ... ]` |
| `for x in xs:` | `each x in xs [ ... ]` |
| `range(10)` | `0..10` |
| `list`, `dict`, `set` | `List[T]`, `Map[K, V]`, `Set[T]` |
| `None` | `none` |
| `try` / `except` / `raise` | `ask ... else`, `match`, `fail` |
| type hints | real types, checked before the program runs |

What will feel different: types are required on function parameters and
checked by the compiler; a list holds one type; whole numbers have a fixed
size (`i32`, `i64`) and overflow is an error instead of growing. In return,
compiled programs usually run much faster.

## From JavaScript and TypeScript

```js
function total(inputs) {
  let sum = 0;
  for (const text of inputs) {
    const n = Number.parseInt(text, 10);
    if (Number.isNaN(n) || String(n) !== text) {
      console.log("skipping", text);
      continue;
    }
    sum += n;
  }
  return sum;
}

const inputs = ["12", "7", "oops", "30"];
console.log("total", total(inputs));
```

| JavaScript / TypeScript | Vanta |
|---|---|
| `const x = 5` / `let x = 5` | `x = 5` / `mut x = 5` |
| `function f(a: number): number` | `func f(a: i64) -> i64 [ ... ]` |
| `for (const x of xs)` | `each x in xs [ ... ]` |
| `null`, `undefined`, `?.`, `??` | `T?`, `none`, `??` |
| `throw` / `try` / `catch` | `T ! E`, `fail`, `try`, `ask ... else` |
| `Array`, `Map`, `Set` | `List[T]`, `Map[K, V]`, `Set[T]` |
| `class` | `type` |
| `async` / `await` | `spawn` / `await` on threads |
| `number` | sized types: `i32`, `i64`, `f64`, `u8`, ... |

What will feel different: there is no runtime or browser; Vanta builds
native programs. Numbers have explicit sizes, and mixing `i32` and `f64`
needs `as`.

---

## Where Vanta fits

| | memory | errors | null | runtime / GC |
|---|---|---|---|---|
| **Vanta** | ownership, checked at compile time | `T ! E` values | `T?` | none |
| C | manual | return codes | yes | none |
| C++ | RAII, unchecked | exceptions, `expected` | yes | none |
| Rust | ownership, checked, with lifetimes | `Result` | `Option` | none |
| Zig | manual, allocators | error unions | `?T` | none |
| Odin | manual, allocators | multiple returns | yes | none |
| Go | garbage collected | `error` values | yes | GC + runtime |
| C# / Java | garbage collected | exceptions | yes (nullable types) | GC + VM |
| Lua / Python / JS | garbage collected | exceptions | `nil` / `None` / `null` | GC + interpreter or JIT |

Next: [a tour of Vanta](tour.md), or the [cheat sheet](syntax.md) if you
prefer to see everything at once.
