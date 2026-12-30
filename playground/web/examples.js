// Example programs for the playground's menu. "Find the mistakes" has errors
// on purpose; the others compile and run.
var VANTA_EXAMPLES = [
{ name: "Hello, world", code:
`use std.io

func main() -> i32 [
    io.print("Hello, world!")
    return 0
]
`},
{ name: "Variables", code:
`use std.io

func main() -> i32 [
    name = "Ada" // fixed: cannot change
    mut score = 10 // \`mut\`: can change
    score += 5

    io.print(name)
    io.print(score)

    // Try removing \`mut\` above.
    return 0
]
`},
{ name: "Find the mistakes", code:
`use std.io

enum Light [
    Red
    Yellow
    Green
]

func advice(l: Light) -> str = match l [
    Red: "stop"
    Green: "go"
]

func main() -> i32 [
    count = 0
    count = count + 1
    io.print(advice(Light.Red))
    return 0
]

// This program has two mistakes. The errors are listed on the
// right: click one to jump to it.
`},
{ name: "Your own types", code:
`use std.io

type Player [
    name: str
    hp: i32 = 100 // a default value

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
`},
{ name: "Enums and match", code:
`use std.io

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
`},
{ name: "Errors", code:
`use std.io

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
`},
{ name: "Lists", code:
`use std.io
use std.collections [List]

func main() -> i32 [
    mut scores = List[i32]()
    scores.push(30)
    scores.push(12)
    scores.push(45)

    mut total = 0
    each s in scores [
        total += s
    ]
    io.print(total)
    io.print(scores.len())
    return 0
]
`},
{ name: "Reading input", code:
`use std.io

// Type some names in the Input box below the output, one per
// line, then press Run.
func main() -> i32 [
    mut count = 0
    while (true) [
        match io.read_line() [
            some(line): [
                io.write("Hello, ")
                io.print(line.as_str())
                count += 1
            ]
            none: [ break ]
        ]
    ]
    io.print(count)
    return 0
]
`},
{ name: "Compile-time values", code:
`use std.io

// These functions run while the program compiles; the results
// are stored in the program as plain numbers.
func fib(n: i32) -> i32 [
    when (n < 2) [ return n ]
    return fib(n - 1) + fib(n - 2)
]

func count_primes(limit: i32) -> i32 [
    mut count = 0
    each n in 2..limit [
        mut prime = true
        mut d = 2
        while (d * d <= n) [
            when (n % d == 0) [ prime = false ]
            d += 1
        ]
        when (prime) [ count += 1 ]
    ]
    return count
]

const FIB_20 = fib(20)
const PRIMES = count_primes(100)

assert FIB_20 == 6765 // checked when compiling

func main() -> i32 [
    io.print(FIB_20)
    io.print(PRIMES)
    return 0
]
`},
{ name: "JSON, dates and dice", code:
`use std.io
use std.json
use std.random
use std.time [DateTime]

func main() -> i32 ! json.ParseError [
    text = "{\\"name\\": \\"Ada\\", \\"born\\": \\"1815-12-10\\", \\"langs\\": [\\"C\\", \\"Vanta\\"]}"
    person = try json.parse(text)

    io.print(person.get_str("name") ?? "nobody")
    born = DateTime.parse(person.get_str("born") ?? "") ?? DateTime()
    io.print(born.format("Born on a %A, %B %d %Y"))
    io.print(DateTime.now().year - born.year)

    // Build JSON and print it.
    mut roll = json.Value.object()
    roll.set("dice", json.Value.int(random.int(1, 6)))
    roll.set("at", json.Value.text(DateTime.now().date_text().as_str()))
    io.print(roll)
    return 0
]
`},
];
