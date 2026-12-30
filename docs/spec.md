# Vanta 0.2 language reference

This document describes the language accepted by the Vanta 0.2 compiler. It is
written from the compiler's parser and checker. Constructs that the parser
accepts but the compiler does not support are marked **Not in 0.2**.

For a quick overview see [syntax.md](syntax.md). Types are covered in detail
in [types.md](types.md), ownership in [memory.md](memory.md).

Contents:

1. [Lexical structure](#lexical-structure)
2. [Grammar](#grammar)
3. [Modules and files](#modules-and-files)
4. [Declarations](#declarations)
5. [Types](#types)
6. [Expressions](#expressions)
7. [Statements](#statements)
8. [Patterns](#patterns)
9. [Errors](#errors)
10. [Generics](#generics)
11. [Interfaces](#interfaces)
12. [Ownership and borrowing](#ownership-and-borrowing)
13. [Regions and tactics](#regions-and-tactics)
14. [Concurrency](#concurrency)
15. [Unsafe code and C interop](#unsafe-code-and-c-interop)
16. [Compile-time evaluation](#compile-time-evaluation)
17. [Program entry and panics](#program-entry-and-panics)
18. [Tests](#tests)

## Lexical structure

### Source files

Source files have the extension `.va` and are UTF-8. A byte order mark at the
start and a first line starting with `#!` are ignored.

### Whitespace and line breaks

Spaces, tabs and carriage returns separate tokens. Line breaks end
statements, except:

* inside `( )` and inside array literals,
* after a binary operator at the end of a line,
* before a line that starts with `.` followed by a name (a method chain).

A `;` may also end a statement. Indentation has no meaning.

### Bracket adjacency

Whether `[` touches the previous token matters:

| Form | Meaning |
|---|---|
| `name[...]`, `)[...]`, `][...]` (no space) | index, slice, generic arguments, array type |
| `name [...]` (space or line break before `[`) | a block or an array literal |

The same holds for `(` after a line break (it starts a new expression) and
for `?` in types (`T?` must touch `T`).

### Comments

| Form | Meaning |
|---|---|
| `// ...` | line comment |
| `/* ... */` | block comment; block comments nest |
| `/// ...` | documentation comment for the next item or member (used by `vanta doc`) |
| `//// ...` | four or more slashes: an ordinary comment |

### Identifiers

An identifier starts with an ASCII letter or `_` and continues with ASCII
letters, digits and `_`. Identifiers are case-sensitive. A lone `_` is the
wildcard pattern.

### Keywords

Reserved:

```text
alias as ask assert await break by claim compile const continue defer deinit
each else ensure enum export extern fail false for func impl in init
interface internal is match module mut none null own private property
public ref region require return self spawn static test true try type
unsafe use var when while with yield
```

Contextual (ordinary identifiers elsewhere): `task` (in `task t = spawn ...`),
`distinct` (in `type T = distinct U`), `get` and `set` (in properties),
`Self` (in types). `let` is not a keyword; using it gives an error with a hint.

### Literals

| Kind | Syntax |
|---|---|
| integer | `123`, `1_000`, `0xFF`, `0b1010`, `0o17` |
| float | `1.5`, `1e9`, `2.5E-3`, `1_000.5` (digits on both sides of `.`) |
| character | `'a'`, `'\n'`, `'\u{E9}'` |
| string | `"text"`; may span lines |
| boolean | `true`, `false` |
| absent value | `none` (optionals), `null` (pointers and function values) |

Letters directly after a number are an error (there are no suffixes). An
integer literal larger than `u64::MAX` is an error (V0105).

Escape sequences: `\n \t \r \0 \\ \" \' \{ \}`, `\xHH` and `\u{H...}` (1 to 6
hex digits, a Unicode scalar value).

### Operators and punctuation

```text
+  -  *  /  %  +%  -%  *%  &  |  ^  ~  <<  >>  !  &&  ||  ??
== != <  <= >  >=  =  += -= *= /= %= &= |= ^= <<= >>=
.  ..  ..=  ,  :  ;  ->  ?  (  )  [  ]
```

## Grammar

The grammar below is derived from the parser (`src/syntax/parser.rs`). It
uses EBNF: `{ x }` is zero or more, `[ x ]` is optional, `|` separates
alternatives, and quoted text is literal. `NL` is a line break that ends a
statement. `JOINED` means the next token touches the previous one.

```text
File        = { NL } [ "module" Path NL ] { Use | Item } ;
Path        = Ident { "." Ident } ;
Use         = "use" Path [ "as" Ident | JOINED? "[" Ident { "," Ident } "]" ] NL ;

Item        = [ Doc ] [ Visibility ] ItemKind ;
Visibility  = "public" | "private" | "internal" ;
ItemKind    = Func
            | "extern" [ String ] Func                 (* no body *)
            | "export" [ String ] Func
            | "unsafe" Func
            | "extern" "type" TypeDecl
            | "type" TypeDecl
            | Enum | Interface | Impl
            | "alias" Ident [ Generics ] "=" Type
            | "const" Ident [ ":" Type ] "=" Expr
            | "var" Ident ":" Type [ "=" Expr ]
            | "compile" ( ItemBlock | "when" "(" Expr ")" ItemBlock [ "else" ( ItemBlock | CompileWhen ) ] )
            | "assert" Expr [ "," String ]
            | "test" String Block ;
ItemBlock   = "[" { Item } "]" ;

Func        = "func" Name [ Generics ] "(" [ Params ] ")" [ "->" Type [ "!" Type ] ]
              { Contract } [ FuncBody ] [ Tactics ] ;
Params      = Param { "," Param } ;
Param       = [ "mut" | "own" ] ( "self" | Ident { "," Ident } ":" Type ) ;
Contract    = ( "require" | "ensure" ) Expr ;
FuncBody    = Block | "=" Expr | Rules ;
Rules       = { NL "when" Expr ":" Expr } NL "else" ":" Expr ;
Tactics     = "by" ( Tactic | "[" Tactic { "," Tactic } "]" ) ;
Tactic      = Name [ JOINED "(" Expr ")" ] ;

Generics    = JOINED "[" GenParam { "," GenParam } "]" ;
GenParam    = Ident [ ":" ( "type" | ConstType | Bound { "+" Bound } ) ] ;

TypeDecl    = Ident [ Generics ]
              ( "=" "distinct" Type NL
              | "=" Type "with" Type { "with" Type } NL
              | [ "with" Type { ( "," | "with" ) Type } ] { "require" Expr } Members ) ;
Members     = "[" { [ Doc ] [ Visibility ] Member } "]" ;
Member      = Ident ":" Type [ "=" Expr ]                          (* field *)
            | { "static" | "unsafe" } Func                          (* method *)
            | "init" "(" [ Params ] ")" Block
            | "deinit" Block
            | "property" Ident ":" Type "[" [ Getter ] [ Setter ] "]" ;
Getter      = "get" ( "=" Expr | Block ) ;
Setter      = "set" "(" Ident ")" Block ;

Enum        = "enum" Ident [ Generics ] [ ":" Type ] "[" { Variant | Member } "]" ;
Variant     = Ident [ "(" [ VField { "," VField } ] ")" | "=" Expr ] ( NL | "," ) ;
VField      = [ Ident ":" ] Type ;

Interface   = "interface" Ident [ Generics ] "[" { [ "static" ] Func } "]" ;
Impl        = "impl" [ Generics ] Type "for" Type "[" { [ Visibility ] [ "static" ] Func } "]" ;

Type        = ( "func" "(" [ Type { "," Type } ] ")" [ "->" Type ]
              | "ref" JOINED "[" Type "]"
              | "Self"
              | Path [ JOINED "[" TypeArg { "," TypeArg } "]" ] )
              { JOINED "[" Expr "]" | JOINED "?" } ;
TypeArg     = Type | Expr ;

Block       = "[" { Stmt } "]" ;
Stmt        = ( "return" [ Expr ]
              | "yield" Expr
              | "fail" Expr
              | "break" | "continue"
              | "defer" ( Block | Stmt )
              | "when" "(" Expr ")" Block { "else" "when" "(" Expr ")" Block } [ "else" Block ]
              | "while" "(" Expr ")" Block [ Tactics ]
              | "each" [ "ref" ] Ident [ "," [ "ref" ] Ident ] "in" Expr Block [ Tactics ]
              | "claim" [ "mut" ] Expr { "," Expr } Block
              | "region" Ident Block [ "->" Ident ] [ Tactics ]
              | "unsafe" Block
              | "assert" Expr [ "," Expr ]
              | "compile" ( Block | "when" "(" Expr ")" Block [ "else" Block ] )
              | "const" Ident [ ":" Type ] "=" Expr
              | "task" Ident "=" Expr
              | Ident ":" Type [ "=" Expr ]
              | Block
              | Expr [ AssignOp Expr ] ) ( NL | ";" | before "]" ) ;
AssignOp    = "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>=" ;

Expr        = Range ;
Range       = ( ".." | "..=" ) [ Binary ] | Binary [ ( ".." | "..=" ) [ Binary ] ] ;
Binary      = Unary { BinOp Unary | "is" Pattern } ;    (* precedence table below *)
Unary       = ( "-" | "!" | "~" | "try" | "ref" | "spawn" ) Unary
            | "ask" Unary "else" Block
            | "await" ( "[" Expr { "," Expr } "]" | Unary )
            | Postfix ;
Postfix     = Primary { "." Name | "(" [ Args ] ")" | JOINED "[" Expr { "," Expr } "]" } ;
Args        = Arg { "," Arg } ;
Arg         = [ Ident ":" ] Expr ;
Primary     = Literal | "self" | Ident | "(" Expr ")"
            | "[" [ Expr ( ";" Expr | { "," Expr } ) ] "]"     (* array literal *)
            | "match" Expr "[" { Arm } "]" ;
Arm         = Pattern { "|" Pattern } [ "when" Expr ] ":" ( Block | Expr ) ;

Pattern     = "else" | "_" | "none"
            | Path [ JOINED "(" [ Pattern { "," Pattern } ] ")" ]
            | LitPattern [ ( ".." | "..=" ) LitPattern ] ;
LitPattern  = [ "-" ] ( Int | Float | String | Char | "true" | "false" ) ;
```

## Modules and files

Every `.va` file is a module. `module a.b` at the top names it; the name is
optional for a single-file program. In a project, `src/main.va` (or
`src/lib.va` for a library) is the entry module.

`use a.b` loads the module from `src/a/b.va` (or from a directory `src/a/b/`)
relative to the project's source root, or from a dependency: the first part
of a dependency's module path is the package name, and its entry file is its
`src/lib.va`. `use std.x` loads the standard library module `x`.
`std.core` (with `String`, `concat`, `to_string`, the language interfaces and
more) is always loaded and its public names are visible without `use`.

| Form | Effect |
|---|---|
| `use std.io` | the module is reachable by its last name: `io.print(...)` |
| `use std.strings as s` | reachable as `s` |
| `use std.collections [List, Map]` | `List` and `Map` usable without a prefix; the module name is also bound |

Modules may import each other in cycles. The order of items in a file does
not matter. The entry module (`src/main.va`) cannot be imported by other
modules; put shared code in its own module. In a library package,
`src/lib.va` is the module named after the package, so the package's own
tests import it the same way dependents do: `use mylib [Thing]`.

### Visibility

| Marker | Visible from |
|---|---|
| `public` | every package |
| none (default) | every module of the same package |
| `internal` | every module of the same package |
| `private` | only the declaring module (or type, for members) |

Methods and fields have the same markers. Members without a marker are visible
wherever the type is visible within the package; `public` members of a
`public` type are visible to other packages.

## Declarations

### Functions

<!-- run -->
```vanta
use std.io

func area(w: f64, h: f64) -> f64 [
    return w * h
]

func perimeter(w, h: f64) -> f64 = 2.0 * (w + h)

func greet(name: str, greeting: str) [
    io.write(greeting)
    io.write(", ")
    io.print(name)
]

func main() -> i32 [
    io.print(area(2.0, 3.0))
    io.print(perimeter(h: 1.0, w: 2.0))
    greet("ada", "hello")
    greet("ada", greeting: "hi")
    return 0
]
```

```text
6.0
6.0
hello, ada
hi, ada
```

* The body is a block, `= expression`, or ordered rules (below).
* Arguments may be named. Positional arguments come before named ones.
  Parameters cannot have default values in 0.2.
* A function without `->` returns nothing (`void`). A function whose return
  type is not `void` must return on every path (V0230).
* Functions cannot be nested and cannot capture locals.

#### Ordered rules

A function can list its result as rules, one per line after the signature.
The conditions are checked from top to bottom; the first true one gives the
result. A final `else:` is required and gives the result when no rule matches.

<!-- run -->
```vanta
use std.io

func retry_delay(attempt: i32) -> i32
    when attempt >= 8: 2000
    when attempt > 0: attempt * 250
    else: 0

func main() -> i32 [
    io.print(retry_delay(0))
    io.print(retry_delay(3))
    io.print(retry_delay(12))
    return 0
]
```

```text
0
750
2000
```

Rules are the same as `when (cond) [ return value ]` for each rule followed by
`return value` for `else`; contracts and tactics are written before the first
`when`.

### Contracts

`require` conditions are checked on entry, `ensure` conditions on every
return; in `ensure`, `result` is the returned value. Contracts are checked in
the `debug` profile and removed in `release` (profile key `contracts`). A
failed contract panics with `contract violated: require ...`.

`ensure` is checked at every `return`, including returns inside `match` arms
and value blocks.

### Structures

```vanta
type Account [
    owner: String
    balance: i64 = 0
    private pin: u16 = 0

    init(owner: str) [
        self.owner = String.from(owner)
    ]

    deinit [
    ]

    func can_pay(amount: i64) -> bool = balance >= amount

    func pay(mut self, amount: i64) [
        self.balance -= amount
    ]

    static func empty() -> Account = Account("nobody")

    property in_cents: i64 [
        get = balance * 100
    ]
]
```

* Fields may have default values. Construction with named arguments
  (`Point(x: 1.0)`) fills omitted fields with their defaults, or zero for
  types that have a zero value (V0235 otherwise). Positional construction
  must give every field.
* When the type has an `init`, `Type(args)` calls it instead; fields not set
  by `init` keep their defaults.
* `deinit` runs when the value is dropped, before its fields are dropped.
* Inside methods, fields and other methods can be used without `self.`.
* A method without a receiver mode reads `self`; `mut self` may change it;
  `own self` consumes it. `static func` has no receiver.
* `property` defines computed members with `get` (expression or block) and
  optional `set(value) [ ... ]`.
* When the type has no `init` and no components, an array literal can
  construct it if the type is known: `p: Point = [1.0, 2.0]`.

### Composition

`type T with A, B [ ... ]` embeds `A` and `B` as components. Their fields and
methods are promoted to `T`; the component itself is `t.A`. Construction
names a component like a field: `T(A: A(...))`. `type T = A with B` declares
a composite with no extra members. Components are dropped after `T`'s own
fields.

### Enumerations

<!-- run -->
```vanta
use std.io

enum Level: u8 [
    Low = 1
    High = 10

    func doubled() -> u8 = (self as u8) * 2
]

enum Token [
    Number(f64)
    Op(char)
    Name(text: str)
    End
]

func describe(t: Token) -> str = match t [
    Number(_): "number"
    Op(c) when c == '+': "plus"
    Op(_): "operator"
    Name(n): n
    End: "end"
]

func main() -> i32 [
    io.print(Level.High.doubled())
    io.print(describe(Token.Op('+')))
    io.print(describe(Token.Name(text: "x")))
    io.print(Level.Low == Level.Low)
    return 0
]
```

```text
20
plus
x
true
```

* An enum without payloads is an integer (`i32`, or the type after `:`).
  Variants may have explicit values; others count up from the previous one.
* Variants may carry payloads, positional or named. An enum with payloads
  cannot choose a representation (V0206).
* Enums may have methods and generic parameters (`enum Maybe[T]`).
* Variants are written `Enum.Variant`; inside patterns the enum name may be
  left out.

### Interfaces and implementations

See [Interfaces](#interfaces).

### Aliases and distinct types

`alias Name = Type` (optionally generic: `alias Pair[T] = T[2]`) gives another
name for a type. `type Name = distinct Type` creates a new type with the same
representation; convert with `Name(value)` and `value as Type`.

### Constants and global variables

`const NAME [: T] = expr` declares a compile-time constant (see
[Compile-time evaluation](#compile-time-evaluation)). `var name: T = expr`
declares a mutable global variable; the type is required, the initializer must
be constant, and every read or write needs `unsafe` (V0802). Views other than
`str` cannot be stored in globals (V0301).

## Types

| Form | Meaning |
|---|---|
| `i8`...`i64`, `u8`...`u64`, `isize`, `usize`, `f32`, `f64`, `bool`, `char` | primitives |
| `str` | UTF-8 text view |
| `void`, `never` | no value; does not return |
| `T[N]` | array of `N` elements |
| `span[T]` | view of contiguous elements |
| `ref[T]` | read-only reference |
| `ptr[T]` | raw pointer |
| `T?` | optional |
| `T ! E` | result (return types only) |
| `func(A, B) -> R` | function pointer |
| `dyn[I]` | interface object |
| `task[T]` | handle of a spawned task |
| `Name`, `Name[Args]`, `module.Name` | declared types |
| `Self` | the enclosing type, in methods and interfaces |

Details, sizes and conversions: [types.md](types.md).

## Expressions

### Operator precedence

Higher rows bind tighter. All binary operators are left-associative except
`??`. Comparison operators cannot be chained (`a < b < c` is an error).

| Level | Operators | Notes |
|---|---|---|
| 13 | `.name`, `f(args)`, `x[i]` | postfix |
| 12 | `-x`, `!x`, `~x`, `try x`, `ref x`, `spawn f()`, `await t` | prefix |
| 11 | `as` | conversion |
| 10 | `*` `/` `%` `*%` | |
| 9 | `+` `-` `+%` `-%` | |
| 8 | `<<` `>>` | |
| 7 | `&` | |
| 6 | `^` | |
| 5 | `|` | |
| 4 | `==` `!=` `<` `<=` `>` `>=` `is` | non-associative |
| 3 | `&&` | short-circuit |
| 2 | `||` | short-circuit |
| 1 | `??` | right-associative |
| 0 | `a..b`, `a..=b`, `..b`, `a..` | ranges |

Unlike C, `&`, `^` and `|` bind tighter than comparisons, so
`flags & MASK == 0` means `(flags & MASK) == 0`.

### Names and paths

A name refers to a local, parameter, constant, function, type or module.
`module.name` refers to a public item of an imported module. `Type.member`
refers to a static method, an enum variant or a constant.

### Calls

`f(a, b)`, `f(x: a)`, `value.method(args)`, `Type.static_method(args)`,
`Type(fields)` (construction), `Enum.Variant(payload)`. Generic arguments are
given in brackets right after the name: `f[i32](x)`, `List[str]()`.

### Indexing and slicing

`a[i]` indexes arrays, spans, `str` (as bytes via `.bytes()`), pointers
(unsafe) and types implementing `Index[T]`. `a[lo..hi]`, `a[lo..=hi]`,
`a[..hi]`, `a[lo..]` produce a `span[T]`, or a `str` when slicing a `str`.
All indexes and ranges are checked at run time.

### Array literals

`[a, b, c]` and `[value; count]` (count must be constant; the value must be
copyable).

### `match`

`match` is an expression. Each arm is `pattern: expression` or
`pattern: [ statements ]`; a block arm produces a value with `yield`. Arms are
tried in order. Matches must be exhaustive (V0252). See [Patterns](#patterns).

### `is`

`value is pattern` tests a pattern and returns `bool`. Inside a `when`
condition, bindings from the pattern are visible in the `when` block.

### Conditional value

There is no `if` expression; use `match` on a `bool`:
`sign = match x < 0 [ true: -1 else: 1 ]`.

### Built-in functions

| Function | Meaning | Safe |
|---|---|---|
| `sizeof[T]`, `alignof[T]` | size and alignment as `usize` | yes, constant |
| `addr(place)` | `ptr[T]` to a place | yes |
| `panic(message)` | stop the program; type `never` | yes |
| `zeroed[T]()` | an all-zero `T` | yes for types with a zero value |
| `utf8_str(bytes)` | validate a `span[u8]` as `str?` | yes |
| `raw_span[T](p, n)`, `raw_str(p, n)` | make a view from a pointer and a length | unsafe |
| `volatile_load[T](p)`, `volatile_store[T](p, v)` | volatile memory access | unsafe |

Built-in methods: `.len()` on `str`, spans and arrays; `str.bytes()`;
`.as_ptr()`; `str.compare(other)` (-1, 0 or 1); `ptr.is_null()`;
`ptr.offset(n)` (unsafe); on optionals and results `.is_some()`,
`.is_none()`, `.is_ok()`, `.is_err()`, `.unwrap()`.

## Statements

### Declaration and assignment

`name = expr` declares `name` if no local of that name is visible, otherwise
assigns to it. `name: T = expr` always declares.

Locals do not change unless they are declared with `mut`:

| Form | Declares |
|---|---|
| `name = expr`, `name: T = expr` | a local that cannot change |
| `mut name = expr`, `mut name: T = expr` | a local that can be assigned and changed |
| `name: T`, `mut name: T` | a local without a value: arrays are zero-filled, other types must be assigned on every path before use (V0317); it can be assigned |

Assigning to a local that cannot change, changing it with a compound
assignment, calling a `mut self` method on it, passing it to a `mut`
parameter or iterating it with `each ref` to write its elements is V0308. A
`mut` local that never changes is warning V0006.

A declaration cannot reuse the name of a local that is visible, in the same
block or an enclosing one (V0504): there is no shadowing. Constants,
functions, types and modules cannot be assigned (V0310, V0311).

Compound assignment: `+= -= *= /= %= &= |= ^= <<= >>=`. On strings, `+=` is not
supported; use `push`.

A value that is computed and not used is a warning (V0003); a call returning
a result that is not used is an error (V0239).

### `when`

```vanta
x = 5
when (x > 3) [
    io.print("big")
] else when (x > 1) [
    io.print("medium")
] else [
    io.print("small")
]
```

The condition must be `bool` and parenthesized.

### `while`

`while (cond) [ body ]`, optionally followed by loop tactics (`by unroll(4)`).

### `each`

| Form | Iterates over |
|---|---|
| `each x in lo..hi` / `lo..=hi` | integers; both bounds required |
| `each x in array_or_span` | elements, copied (must not need drop, V0303) |
| `each ref x in array_or_span` | references to elements; writable if the collection is mutable (a local or a `mut` parameter), read-only otherwise |
| `each i, x in ...` / `each i, ref x in ...` | index (`usize`) and element |
| `each c in some_str` | characters (`char`) |
| `each x in value` | a type implementing `AsSpan[T]` (its span) or `Iterator[T]` (calls `next` until `none`) |

The collection cannot be changed by other code during the loop.

### `break`, `continue`, `return`, `yield`, `fail`

`break` and `continue` apply to the innermost loop. `return` leaves the
function. `yield` produces the value of a `match` arm block or a region.
`fail e` returns an error (see [Errors](#errors)).

### `defer`

`defer statement` or `defer [ block ]` runs when the enclosing block ends, on
every exit path, in reverse order of declaration. Deferred code cannot
contain `return`, `yield`, `break`, `continue` or `try` (V0224) and cannot
move values declared outside it (V0316).

### `assert`

`assert cond` or `assert cond, "message"` panics if `cond` is false, in every
profile. At top level (outside functions) `assert` is a static assertion,
checked at compile time.

### Blocks

A block `[ ... ]` on its own line is a statement with its own scope.

### Other statements

`claim` ([ownership](#ownership-and-borrowing)), `region`
([regions](#regions-and-tactics)), `task` ([concurrency](#concurrency)),
`unsafe` ([unsafe](#unsafe-code-and-c-interop)), `compile`
([compile time](#compile-time-evaluation)), `const` (a local constant).

### Warnings

| Code | Warning |
|---|---|
| V0001 | unused local variable (prefix the name with `_` to silence) |
| V0002 | unreachable statement |
| V0003 | value computed but not used |
| V0004 | condition is always true or always false |
| V0005 | unreachable `match` arm |
| V0006 | local declared `mut` that never changes |

## Patterns

| Pattern | Matches |
|---|---|
| `_` or `else` | anything |
| `name` | anything, binding it to `name` (or a unit variant of that name) |
| `42`, `-1`, `'a'`, `"text"`, `true` | an equal literal |
| `1..10`, `'a'..='z'` | a value in the range |
| `Variant(p1, p2)`, `Enum.Variant(...)` | an enum variant with matching payload |
| `some(p)`, `none` | optionals |
| `ok(p)`, `err(p)` | results |
| `p1 | p2` (in `match` arms) | either pattern; alternatives cannot bind names (V0250) |
| `pattern when cond` (in `match` arms) | the pattern, if `cond` is true |

Bindings of values that need drop refer to the matched value; they do not move
out of it. The exception: `some(v)`, `ok(v)` and `err(e)` on a temporary (such
as a call result) move the payload into the binding
([memory.md](memory.md#moving-out-of-a-match)).

Exhaustiveness is checked for `bool`, optionals, results and enums. Other
types (integers, strings, ...) need an `else` or `_` arm. In 0.2 the check
looks only at the outermost pattern: `err(A)` and `err(B)` together do not
cover `err(_)` even if `A` and `B` are all the variants, so add a catch-all arm
or match the inner value separately.

<!-- fails -->
```vanta
enum Color [
    Red
    Green
    Blue
]

func name(c: Color) -> str = match c [  // error[V0252]
    Red: "red"
    Green: "green"
]
```

```text
error[V0252]: match is not exhaustive: missing `Blue`
  --> example.va:7:30
   |
 7 | func name(c: Color) -> str = match c [  // error[V0252]
   |                              ^^^^^^^^^^^^^^^^^^^^^^^^^^ not all values are handled
   |
   = help: add arms for `Blue`, or an `else: ...` arm
```

## Errors

A function that can fail has the return type `T ! E`. `E` can be any type
that is not a view (except `str`); usually an enum.

<!-- run -->
```vanta
use std.io

enum ConfigError [
    Missing
    TooLarge(i64)
]

func parse_size(n: i64) -> i64 ! ConfigError [
    when (n < 0) [ fail ConfigError.Missing ]
    when (n > 100) [ fail ConfigError.TooLarge(n) ]
    return n * 2
]

func total(a: i64, b: i64) -> i64 ! ConfigError [
    x = try parse_size(a)
    y = try parse_size(b)
    return x + y
]

func main() -> i32 [
    match total(10, 500) [
        ok(v): io.print(v)
        err(TooLarge(n)): io.print(n)
        err(_): io.print("missing")
    ]
    r = total(1, 2)
    io.print(r.unwrap())
    return 0
]
```

```text
500
6
```

* `fail e` returns the error `e`. It needs a function with an error type
  (V0225).
* A returned `T` value is wrapped as success automatically.
* `try expr` returns the error to the caller if `expr` failed, otherwise gives
  the success value. The error types must be the same; there is no automatic
  conversion.
* `try` also works on optionals in a function that returns an optional:
  `try x` returns `none` if `x` is `none`.
* Ignoring a result is an error (V0239). Handle it with `match`, `is`, `try`,
  `.unwrap()`, or check it with `.is_ok()`.
* `.unwrap()` panics if the result is an error or the optional is `none`.
* `void ! E` is a function that returns nothing or fails.

### `ask`

`ask expr else [ handler ]` handles a failure where it happens. If `expr`
succeeds, `ask` gives its value. If it fails, the handler runs with the error
bound to `error`; the handler must leave (`return`, `fail`, `break`,
`continue`) or give a replacement value with `yield`.

<!-- run -->
```vanta
use std.io

enum ParseError [ Empty, NotANumber ]

func parse(text: str) -> i32 ! ParseError [
    when (text.len() == 0) [ fail ParseError.Empty ]
    mut n = 0
    each c in text [
        when (c < '0' || c > '9') [ fail ParseError.NotANumber ]
        n = n * 10 + (c as i32 - '0' as i32)
    ]
    return n
]

func parse_or(text: str, fallback: i32) -> i32 [
    n = ask parse(text) else [
        when (error is ParseError.Empty) [ io.print("empty input") ]
        yield fallback
    ]
    return n
]

func main() -> i32 [
    io.print(parse_or("42", 0))
    io.print(parse_or("", 7))
    return 0
]
```

```text
42
empty input
7
```

`ask expr else [ ... ]` is the same as
`match expr [ ok(v): v  err(error): [ ... ] ]`.

There are no exceptions. A panic is not an error value and cannot be caught.

## Generics

Types, functions, enums, aliases and implementations can have generic
parameters:

| Parameter | Meaning |
|---|---|
| `T` or `T: type` | any type |
| `T: Ord + Copy` | a type implementing all listed interfaces |
| `N: usize` (any integer type, `bool` or `char`) | a constant |

Generic arguments are inferred from function arguments where possible and
can be given explicitly: `largest[i64](a, b)`, `Stack[i32, 8]()`. Inside a
generic function, only operations allowed by the bounds may be used on `T`
(for example `<` needs `Ord`, copying out of a span needs `Copy`).

Generic types may state requirements on their parameters, checked for every
instance:

<!-- fails -->
```vanta
type Ring[N: usize] require N > 0 [  // error[V0405]
    data: i32[N]
]

func main() -> i32 [
    r = Ring[0]()  // the use that violates the requirement
    return 0
]
```

```text
error[V0405]: `Ring[0]` violates its requirement `require N > 0`
 --> example.va:1:6
  |
1 | type Ring[N: usize] require N > 0 [  // error[V0405]
  |      ^^^^ requirement declared here
  |
  = help: choose generic arguments that satisfy the requirement
```

Generics are compiled by monomorphization: every distinct instance becomes
separate C code. A generic function used as a value must have explicit
arguments (V0214). A view type can be a generic argument only where the
parameter is used for read-only data (V0301). A view is never a generic
argument of a type, so `List[str]` is rejected; use `List[String]`.

## Interfaces

<!-- run -->
```vanta
use std.io

interface Shape [
    func area() -> f64
    func describe() [
        io.write("area ")
        io.print(self.area())
    ]
]

type Square [
    side: f64
]

impl Shape for Square [
    func area() -> f64 = side * side
]

type Circle [
    r: f64
]

impl Shape for Circle [
    func area() -> f64 = 3.0 * r * r
    func describe() [
        io.print("a circle")
    ]
]

func largest[T: Shape](a: T, b: T) -> f64 [
    when (a.area() > b.area()) [ return a.area() ]
    return b.area()
]

func show(s: dyn[Shape]) [
    s.describe()
]

func main() -> i32 [
    io.print(largest(Square(side: 2.0), Square(side: 3.0)))
    show(Square(side: 2.0))
    show(Circle(r: 1.0))
    return 0
]
```

```text
9.0
area 4.0
a circle
```

* An interface lists method signatures; a method with a body is a default.
* `impl I for T [ ... ]` implements it; default methods may be overridden.
  Every method without a default must be implemented with a matching
  signature (V0208).
* `impl[T] I for Wrapper[T]` implements an interface for every instance.
* Generic bounds use static dispatch; `dyn[I]` uses a vtable. `dyn[I]` is a
  view, so it cannot outlive the value it refers to, and `own self` methods
  cannot be called through it (V0237).
* **Not in 0.2:** `static func` in interfaces. The parser accepts it, but a
  static interface method must have a body and the body cannot construct
  `Self`, so it cannot be implemented usefully.
* Marker interfaces (`Copy`, `Eq`, `Ord`, `Numeric`, `Integer`, `Float`,
  `Send`) are implemented by the compiler and cannot be implemented by hand
  (V0513). The language uses `Iterator[T]`, `AsSpan[T]`, `Index[T]`,
  `AsStr` and `Display` ([types.md](types.md#interfaces-and-dynI)).

## Ownership and borrowing

The rules are summarized here; [memory.md](memory.md) has examples and the
list of limits.

* A type with a `deinit`, or containing such a type, needs drop. Values of
  such types are moved, not copied, and dropped at the end of their scope.
* Use after move is an error (V0315), tracked through all control flow.
* A value cannot be moved out of a field, element or reference (V0305).
* Parameters are read-only by default. `mut p` lets the function change the
  caller's variable; the argument must be a place (V0306) and must not be
  used by another argument of the same call (V0307). `own p` takes ownership.
* `claim mut p [ ... ]` writes to a parameter within the block and makes the
  parameter `mut` for callers; writes outside a claim are rejected (V0308).
* Views (`str`, `span`, `ref`, `dyn`, and types containing them) cannot
  outlive their source (V0302) and freeze it while they exist (V0309).

## Regions and tactics

A region is a named block that computes a value. Tactics attached with `by`
tell the compiler how to optimize it.

<!-- run -->
```vanta
use std.io

func dot(a: span[f64], b: span[f64]) -> f64 [
    region products [
        mut sum = 0.0
        each i in 0..a.len() [
            sum += a[i] * b[i]
        ]
        yield sum
    ] -> result by [reduce, simd]
    return result
]

func count_even(n: i64) -> i64 [
    region counting [
        mut found: i64 = 0
        each i in 0..n [
            when (i % 2 == 0) [ found += 1 ]
        ]
        yield found
    ] -> total by [parallel, reduce]
    return total
]

func main() -> i32 [
    x: f64[4] = [1.0, 2.0, 3.0, 4.0]
    io.print(dot(x, x))
    io.print(count_even(100000))
    return 0
]
```

```text
30.0
50000
```

Region rules:

* `region name [ ... yield value ] -> output` binds the yielded value to
  `output` after the region. Without `-> output` the region yields nothing.
* A region may read outer locals but not change them, unless the region body
  holds `claim mut` for them (V0613).
* `return`, `fail` and `try` cannot leave a region (V0605); `break` and
  `continue` cannot leave it either.

Tactics:

| Tactic | Allowed on | Effect |
|---|---|---|
| `inline`, `noinline` | functions | C inlining hints |
| `hot`, `cold` | functions, regions | branch-layout hints |
| `simd` | regions, `each` loops | `#pragma omp simd` on the loop (compiled with `-fopenmp-simd`; no OpenMP runtime) |
| `reduce` | regions | marks the accumulator for `simd` and `parallel` |
| `unroll(n)` | regions, `while`, `each` | `#pragma GCC unroll n`; `n` from 1 to 64, default 4 |
| `parallel` | regions | splits the loop across threads |
| `fuse` | regions | accepted, but **not in 0.2**: warning V0612, no effect |

Checked requirements:

* `reduce`: the accumulator is declared in the region before exactly one
  `each` loop, is updated in the loop only with `+= *= &= |= ^=`, is not read
  in the loop, and is yielded (V0610).
* `parallel`: the region contains exactly one `each` loop over a range, array
  or span; the loop has no `break`, `continue`, `unsafe`, `defer`, `spawn` or
  calls through function pointers; outer locals are read-only (V0611).
  Ranges shorter than 4096 iterations run on one thread. At most 64 worker
  threads are used; `VANTA_THREADS` lowers the count. Not available in
  freestanding builds (V0701).
* `simd` and `unroll` need a loop (V0609); `parallel` cannot be put on a loop
  directly (V0606); `simd` on a `while` loop is ignored with a warning (V0607).
* Unknown tactics (V0602), tactics that do not apply to the construct
  (V0603) and duplicate or contradicting tactics (V0604) are errors.

A `parallel` region's iterations may write only the iterated element (`each
ref`) and variables declared inside the loop. Writing another variable, or
passing it as `mut`, is rejected (V0611) unless it is the accumulator of a
`by [parallel, reduce]` region.

## Concurrency

<!-- run -->
```vanta
use std.io

func sum_to(n: i64) -> i64 [
    mut total: i64 = 0
    each i in 1..=n [ total += i ]
    return total
]

func main() -> i32 [
    task a = spawn sum_to(1000)
    task b = spawn sum_to(2000)
    io.print(await a + await b)
    return 0
]
```

```text
2501500
```

* `task name = spawn f(args)` starts `f` on a new OS thread and gives a
  `task[T]` handle. `spawn` needs a direct call of a function, not a method
  (V0702).
* Arguments are moved or copied into the task. `mut` arguments are not
  allowed and raw pointers need `unsafe` (V0703).
* `await t` waits and gives the result. `await [a, b]` waits for several
  tasks and discards their results.
* A task that is never awaited is joined when its handle is dropped. A
  spawned task whose handle is dropped immediately is an error (V0705).
* `spawn` is not available in freestanding builds (V0701).
* The compiler does not prove data-race freedom for memory reached through
  raw pointers, globals or C code; `std.sync` and `std.thread` provide
  mutexes, atomics and more ([stdlib.md](stdlib.md)).

## Unsafe code and C interop

| Construct | Meaning |
|---|---|
| `unsafe [ ... ]` | a block where unchecked operations are allowed |
| `unsafe func f()` | a function that can only be called from unsafe code; its body is unsafe |
| `extern "c_name" func f(x: i32) -> i32` | a function defined in C; calls need `unsafe` |
| `export "c_name" func f(...)` | makes a Vanta function callable from C under `c_name` |
| `extern type T [ fields ]` | a structure with C field order and alignment |

The list of operations that need `unsafe` is in
[memory.md](memory.md#the-safeunsafe-boundary). Extern functions are declared
in the generated C under private names, so they do not clash with C headers.
Extern and export functions cannot be generic (V0801).

<!-- run -->
```vanta
use std.io

extern "abs" func c_abs(x: i32) -> i32

export "vanta_double" func double(x: i32) -> i32 = x * 2

func main() -> i32 [
    mut v: i32 = 0
    unsafe [
        v = c_abs(-21)
    ]
    io.print(double(v))
    return 0
]
```

```text
42
```

`unsafe [ ... ]` is a statement, not an expression. Link C libraries with
`[target.<os>] link = [...]` in `vanta.toml` ([cli.md](cli.md#vantatoml)).
The `c_interop` and `freestanding` examples show both directions
([examples.md](examples.md)).

## Compile-time evaluation

### Constant expressions

These can be evaluated at compile time: literals, other constants, arithmetic,
bitwise and comparison operators, `&&` `||` `!`, `as` conversions,
`sizeof[T]`, `alignof[T]`, constant generic parameters, and array and
structure literals of constants. Constant arithmetic is checked: overflow and
division by zero are compile-time errors (V0406).

**Constants can call functions.** The called function runs at compile time,
and the result is stored in the program as a value:

<!-- run -->
```vanta
use std.io

func fib(n: i64) -> i64 [
    when (n < 2) [ return n ]
    return fib(n - 1) + fib(n - 2)
]

func squares() -> i32[5] [
    mut out: i32[5]
    each i in 0..5 [ out[i] = (i * i) as i32 ]
    return out
]

const FIB_20 = fib(20)
const SQUARES = squares()
assert FIB_20 == 6765

func main() -> i32 [
    io.print(FIB_20)
    io.print(SQUARES[3])
    return 0
]
```

```text
6765
9
```

A function called at compile time can use local variables, assignments,
`when`, `while`, `each` over ranges, arrays and strings, `match` on numbers,
characters, strings and enums without payloads, structures, arrays and
recursion. It cannot do I/O, allocate (`String`, `List`, ...), call C, use
`unsafe` code, references or `mut` parameters, optionals, results, or call
through interfaces and function pointers; the error (V0403) names what
stopped it and the chain of calls that led there:

<!-- fails -->
```vanta
use std.io

func noisy() -> i32 [
    io.print("computing")
    return 1
]

const VALUE = noisy()  // error[V0403]
```

```text
error[V0403]: constant value must be computable at compile time
 --> example.va:8:15
  |
8 | const VALUE = noisy()  // error[V0403]
  |               ^^^^^^^ calls the initializer `Formatter.init`, which cannot run at compile time (reached through `main.noisy` → `std.io.print`)
```

Evaluation stops after 5 million steps or 200 nested calls. A constant may
refer to constants declared after it; two constants that need each other
are an error.

### Static assertions

`assert cond [, "message"]` at top level, or inside `compile [ ... ]`, is
checked at compile time. Inside a function, `compile [ ... ]` may contain only
assertions (V0407).

<!-- fails -->
```vanta
const BUFFER: usize = 1000

assert BUFFER % 64 == 0, "BUFFER must be a multiple of 64"  // error[V0404]
```

```text
error[V0404]: compile-time assertion failed: BUFFER must be a multiple of 64
 --> example.va:3:8
  |
3 | assert BUFFER % 64 == 0, "BUFFER must be a multiple of 64"  // error[V0404]
  |        ^^^^^^^^^^^^^^^^ evaluated to false
  |
  = note: the left side is 40 and the right side is 0
```

### Conditional compilation

`compile when (condition) [ items ] else [ items ]` includes items depending
on the target and build settings. Inside a function, `compile when` selects
between blocks of statements. The condition may use `==`, `!=`, `&&`, `||`,
`!` and these values (V0401 otherwise):

| Value | Type | Values |
|---|---|---|
| `target.os` | string | `"linux"`, `"windows"`, `"freestanding"` |
| `target.arch` | string | `"x86_64"`, `"aarch64"` |
| `build.debug`, `build.release` | bool | from the profile |
| `build.freestanding`, `build.hosted` | bool | from the target |
| `build.test` | bool | true when building tests |
| `build.contracts` | bool | whether contracts are checked |

The branch not taken is parsed but not type-checked.

<!-- run -->
```vanta
use std.io

compile when (target.os == "windows") [
    const PLATFORM = "windows"
] else [
    const PLATFORM = "unix-like"
]

func main() -> i32 [
    io.print(PLATFORM)
    compile when (build.debug) [
        io.print("debug build")
    ] else [
        io.print("optimized build")
    ]
    return 0
]
```

```text
unix-like
debug build
```

## Program entry and panics

A program's entry module must define `main` with no parameters, returning
`i32`, nothing, `i32 ! E` or `void ! E` (V0502). The returned `i32` is the
exit status; returning nothing exits with 0. If `main` returns an error, the
program prints ``error: `main` returned an error`` to standard error and exits
with status 1, so `try` can be used in `main`:

<!-- run -->
```vanta
func load() -> i32 ! str [
    fail "missing config"
]

func main() -> i32 ! str [
    v = try load()
    return v
]
```

```text
error: `main` returned an error
```

The error value itself is not printed in 0.2. Command-line arguments come from `std.env`
(`env.args()`, `env.arg(i)`).

A panic prints a message and the source location to standard error and exits
with status 101:

```text
panic: integer overflow in addition
  at /home/user/hello/src/main.va:5
```

Panics are caused by `panic(...)`, failed `assert`s and contracts, `.unwrap()`
on `none` or an error, and the runtime checks listed in
[memory.md](memory.md#what-is-checked-and-when). They cannot be caught and do
not run `deinit` or `defer`. In freestanding builds a panic executes a trap
instruction.

## Tests

<!-- skip -->
```vanta
test "name of the test" [
    assert 1 + 1 == 2
]
```

`test` blocks may appear in any module of `src/` and in `tests/*.va`. They
are compiled only by `vanta test`, which builds a separate test binary
(`build.test` is true) and runs each test in its own process. A test passes if
it finishes without panicking. See
[cli.md](cli.md#vanta-test).
