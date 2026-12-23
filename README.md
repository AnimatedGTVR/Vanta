![Alt text](Assets/Vanta.png)
# Vanta

**Vanta** is a modern general-purpose and systems programming language designed to scale from everyday software to advanced systems work.

It takes inspiration from languages like Rust, C++, Go, and C#, while keeping its own syntax and structure.

## Goals

Vanta is designed around:

* explicit, readable syntax
* strong mutability rules
* high-level and systems-level development
* multiple ways to solve a problem when more control is needed
* a moderate learning curve with a high skill ceiling
* native-performance-focused development

## Run and build

Vanta checks `when` clauses from top to bottom. This retry policy caps the delay at two seconds. The final `else` supplies a result for every other input.

```vanta
module Main

RetryDelay(attempt: int) -> int
    when attempt >= 8: 2000
    when attempt > 0: attempt * 250
    else: 0

Attempt() -> int = String.ToInt(Env.Args()[0])
Start() -> void = emit(RetryDelay(Attempt()))
```

Install Vanta with a current stable Rust toolchain.

```sh
cargo install --path . --locked
vanta run examples/retry.vanta 3
vanta build examples/retry.vanta -o retry
./retry 3
```

Rule functions and block functions share the same types and calls. Use ordered rules for decisions and block functions for work that needs statements, mutable locals, or loops. `vanta build` compiles both forms into optimized executables for the build machine within the [native subset](docs/getting-started.md#native-builds).

The interpreter also supports systems work such as validating a JSON document on disk.

```sh
vanta run examples/validate_json.vanta plan.json schema.json
```

## Performance

Run `python3 benchmarks/native.py --blood` from the repository root with Blood on `PATH`. Omit `--blood` for a Vanta and Rust comparison. The benchmark uses the same checked integer kernel in all three languages. It checks byte-identical output and verifies that all native binaries reject an overflowing multiplication before alternating process order across seven warm samples.

Measured on one GitHub Actions runner with an AMD EPYC 9V45, Ubuntu 24.04 x86-64, `rustc` 1.100.1, Clang 18.1.3, and Blood 0.0.19. Each native build targets the runner CPU. Medians include process startup. [Benchmark run](https://github.com/AnimatedGTVR/Vanta/actions/runs/51457787033)

| Rounds | Vanta interpreter | Vanta native | Rust native | Blood native |
| ---: | ---: | ---: | ---: | ---: |
| 200,000 | 65.180 ms | 1.319 ms | 1.248 ms | 1.096 ms |
| 20,000,000 | — | 59.341 ms | 59.210 ms | 59.089 ms |

Vanta took 20.3% longer than Blood in the short run and 0.43% longer in the 20-million-round run. This benchmark covers one integer kernel and its process startup cost. Text search, JSON querying, and compression are separate workloads in Blood's [published benchmark suite](https://blood-lang.org/#really-fast).

## First executable milestone

```vanta
module Main;

func Add(let a::int, let b::int)::int {
    return a + b;
}

func Start()::void {
    let answer = Add(20, 22);
    emit("Answer: {answer}");
}
```

Run it with:

```sh
cargo run -- run examples/hello.vanta
```

## Documentation

- [Documentation hub](docs/README.md)
- [Getting started](docs/getting-started.md)
- [Language reference](docs/language-reference.md)
- [Standard library](docs/standard-library.md)
- [Embedding Vanta in Rust](docs/embedding.md)
- [Using Vanta for Abora and ANIX](docs/abora.md)

The documentation describes the current Rust implementation. Features listed under “planned” are design direction, not syntax accepted by the compiler today.

## Standard library

Vanta's first system APIs use qualified names:

```vanta
module Main;

func Start()::void {
    let message = String.Trim("  Hello from Vanta  ");
    File.WriteText("message.txt", message);

    if File.Exists("message.txt") {
        emit(File.ReadText("message.txt"));
    }

    let kernel = Process.Output("uname -s");
    emit("Kernel: {kernel}");
}
```

Available APIs:

| Namespace | Functions |
| --- | --- |
| `String` | `Length`, `Contains`, `StartsWith`, `EndsWith`, `ToUpper`, `ToLower`, `Trim`, `Replace`, `From`, `Split`, `IndexOf`, `Substring`, `ToInt`, `Compare` |
| `List` | `Length`, `Push`, `Contains`, `Join` |
| `Map` | `Has`, `Get`, `GetOr`, `Keys` |
| `Config` | `Parse` |
| `Math` | `Sqrt` |
| `Path` | `Join`, `Parent`, `FileName`, `Extension`, `IsAbsolute`, `Canonicalize` |
| `File` | `Exists`, `ReadText`, `WriteText`, `AppendText`, `Copy`, `Remove` |
| `Dir` | `Exists`, `Create`, `List` |
| `Process` | `Exec`, `Capture`, `Result`, `Exists`, `Exit`, `Run`, `Output` |
| `Env` | `Args`, `Has`, `Get` |
| `System` | `Platform`, `Arch`, `CurrentDir`, `HomeDir` |

`Process.Exec(["git", "fetch", ref])` runs a program with its arguments directly, no shell involved, sharing the terminal, and returns its exit code. `Process.Capture([...])` does the same but returns standard output, failing if the program exits unsuccessfully. Prefer these: `Process.Run` and `Process.Output` take a single command string and execute it through the platform shell, so programs must never put untrusted text into them.

`emitError(value)` writes a line to standard error, like `emit` does to standard output. `Env.Args()` returns the arguments after the program file (`vanta run tool.vanta channel set edge`), and `Process.Exit(code)` ends the program with that exit status.

For Linux automation, `Path.Join` combines a `list<string>` using the host separator, `Path.Canonicalize` resolves an existing path, and `Process.Exists` searches `PATH` for an executable without invoking a shell. Run `cargo run -- run examples/abora_probe.vanta` for a small Abora-oriented system probe.

`Process.Result([program, ...arguments])` never treats a nonzero exit as a Vanta failure. It returns a `ProcessResult` pack with `success`, `code`, `stdout`, and `stderr` fields so installers and package tools can make their own decision. Failure to start the process remains recoverable through `ask ... else`.

`Config.Parse(text)` reads line-oriented `key=value` data into a typed `map<string>`. It supports comments, blank lines, dotted ANIX keys, and single- or double-quoted values. Duplicate keys, malformed lines, bad keys, and invalid escapes are recoverable failures with line numbers.

`Json.Parse`, `Json.Stringify`, `Json.Check`, and `Json.Validate` provide structured JSON and a small schema subset for Abora plans and machine-readable command output. Parse errors include line/column; schema errors include JSON paths and source lines.

```vanta
let release::map<string> = Config.Parse(File.ReadText("/etc/os-release"));
let name = Map.GetOr(release, "PRETTY_NAME", "Unknown Linux");
emit(name);
```

Run `cargo run -- run examples/abora_release.vanta` to inspect the current Linux release without `grep`, `sed`, or a shell.

## Lists and loops

```vanta
module Main;

func Start()::void {
    mut tags::list<string> = ["v3.14"];
    tags = List.Push(tags, "v4.0");

    for tag in tags {
        emit("tag {tag}");
    }
    let count = List.Length(tags);
    for attempt in 1..4 {
        emit("attempt {attempt} for {count} tags");
    }
    emit(tags[0]);
}
```

`for name in start..end` includes both bounds. Descending ranges such as `10..1` reverse automatically, and `1..10 by 2` uses a custom positive step. Every block has its own scope, so a `let` inside a loop body is fresh on each pass. `&&` and `||` only evaluate their right side when it matters.

## Advanced control flow

Vanta supports conditional `while` loops, unconditional `loop` blocks, `break`, and `skip` (`skip` begins the next loop iteration):

```vanta
mut value = 0;
while value < 10 {
    value = value + 1;
    if value % 2 == 0 { skip; }
    if value > 7 { break; }
    emit(value);
}
```

Use `loop` when the exit condition belongs inside the body:

```vanta
mut attempts = 0;
loop {
    attempts = attempts + 1;
    if attempts == 3 { break; }
}
```

`else if` chains are supported, and `%` reports remainder-by-zero and integer-overflow errors as diagnostics.

## Floating-point numbers

The `float` type supports decimal literals, arithmetic, remainder, comparisons, typed parameters and returns, lists, and pack fields. Float operations reject division by zero and non-finite results instead of silently producing infinities or NaN.

```vanta
func Length(let x::float, let y::float)::float {
    return Math.Sqrt(x * x + y * y);
}

let speed::float = Length(3.0, 4.0);
```

## Module configuration

Immutable `let` bindings may appear at module scope. They are evaluated once in source order before `Start`, then made available to every function in that module. Initializers may combine literals and earlier module bindings but cannot call functions or perform I/O.

```vanta
module PlayerController;

let walkSpeed::float = 4.0;
let runSpeed::float = walkSpeed + 3.0;

func CurrentSpeed(let sprinting::bool)::float {
    if sprinting { return runSpeed; }
    return walkSpeed;
}
```

Mutable module state is deliberately rejected. Runtime state belongs to the engine context or an explicitly passed value, keeping script behavior predictable.

## Native engine hosts and member calls

Embedders implement Rust's `NativeHost` trait to expose engine operations. A member call such as `ctx.IsSprintDown()` dispatches as `ScriptContext.IsSprintDown`, with `ctx` passed as the first argument. Built-in calls such as `Math.Sqrt(...)` continue to use their normal namespace.

```vanta
let move = ctx.GetMoveInputWASD(0.0, 0.0);
if ctx.IsSprintDown() {
    ctx.SetUILabel("Sprinting");
}
```

The interpreter contains no ModuCPP-specific state: the engine owns objects, physics, input, and UI while Vanta supplies control flow and calculations. See `examples/player_controller.vanta` and run its mock embedding with `cargo run --example embed_player_controller`.

## FizzBuzz

```vanta
module Main;

func Start()::void {
    for number in 1..100 {
        if number % 15 == 0 {
            emit("FizzBuzz");
        } else if number % 3 == 0 {
            emit("Fizz");
        } else if number % 5 == 0 {
            emit("Buzz");
        } else {
            emit(number);
        }
    }
}
```

Run it with `cargo run -- run examples/fizzbuzz.vanta`.

## Pack types

`pack` defines a product type: every value contains every declared field. Pack names begin with an uppercase letter, construction names each field, and `.` reads fields (including nested fields).

```vanta
pack Position {
    x::int;
    y::int;
}

pack Player {
    name::string;
    position::Position;
}

let player::Player = Player {
    name = "Nova",
    position = Position { x = 4, y = 9 },
};

emit("{player.name}: {player.position.x}");
```

Construction rejects missing, unknown, duplicate, or wrongly typed fields. Pack values participate in equality and can be passed to and returned from typed functions. Fields are read-only in this milestone; pack methods, private fields, `init`, and field mutation come later.

Run the complete example with `cargo run -- run examples/packs.vanta`.

## Handling failures

Standard-library calls that touch the outside world (files, processes, environment, number parsing) can fail. A failure stops the program unless it is acknowledged with `ask ... else`:

```vanta
func ReadVersion(let path::string)::string {
    let text = ask File.ReadText(path) else {
        emit("could not read the version: {error}");
        return "unknown";
    };
    return String.Trim(text);
}
```

Inside the `else` block, `error` holds the failure message. When `ask` binds a value, the `else` block must `return` or call `Process.Exit`; as a statement (`ask File.Remove(path) else { ... };`) it may continue. Program errors such as calling an unknown function or indexing past the end of a list are never caught.

## Modules

```vanta
module Main;
@use Updater.Guard;

func Start()::void {
    if !Guard.Allows("4.0", "v3.14") {
        Process.Exit(1);
    }
}
```

`@use Updater.Guard;` loads `Updater/Guard.vanta` next to the program file, which must declare `module Updater.Guard;`. Functions are private by default; the imported module's `pub func` functions are called through its last name segment (`Guard.Allows`).

## Strings

String literals support the escapes `\n`, `\t`, `\r`, `\0`, `\"` and `\\`, and interpolate variables with `{name}`. Any other escape is an error, so a typo such as `"\R"` is reported instead of silently becoming a letter.

## Comments

```vanta
# A line comment
#! A documentation-style line comment

#| A block comment
   spanning multiple lines. |#
```

## Current Status

Vanta is in early development. The Rust reference implementation currently supports modules and `@use` imports, `pub` and private functions, typed parameters and returns, immutable and mutable bindings, primitive values and `list<T>`, expressions with short-circuit `&&`/`||`, qualified function calls, `if`/`else if`, inclusive and stepped ranges, `for`/`while`/`loop`, `break`/`skip`, `ask ... else` failure handling, comments, string interpolation, streaming output, program arguments and exit status, file and directory access, environment access, and process execution.

The next milestones are expanding native coverage, Vanta-level static type checking and source diagnostics, pack methods and privacy, `pick`, lexical ownership, and typed effects.

**Vanta is not intended to be a beginner-first language.** It assumes some prior programming experience.
