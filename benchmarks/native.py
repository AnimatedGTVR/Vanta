"""Compare checked integer code through Vanta and an equivalent Rust binary."""

from pathlib import Path
from statistics import median
from subprocess import check_output, run, DEVNULL
from tempfile import TemporaryDirectory
from time import perf_counter_ns


ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "examples" / "native_kernel.vanta"
BASELINE = """
fn kernel(rounds: i64, seed: i64) -> i64 {
    let mut index = 0_i64;
    let mut state = seed;
    let mut total = 0_i64;
    while index < rounds {
        state = state.checked_mul(48271).unwrap().checked_rem(2147483647).unwrap();
        total = total.checked_add(state.checked_rem(97).unwrap()).unwrap();
        index = index.checked_add(1).unwrap();
    }
    total
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let rounds = args[0].trim().parse::<i64>().unwrap();
    let seed = args[1].trim().parse::<i64>().unwrap();
    println!("{}", kernel(rounds, seed));
}
"""


def compare(commands, rounds, expected, samples=7):
    print(f"\n{rounds:,} rounds, median of {samples} warm runs")
    args = [str(rounds), "12345"]
    timings = {label: [] for label in commands}
    for label, command in commands.items():
        actual = check_output([*command, *args])
        if actual != expected:
            raise RuntimeError(f"{label} returned {actual!r}, expected {expected!r}")

    entries = list(commands.items())
    for sample in range(samples):
        for label, command in (entries if sample % 2 == 0 else reversed(entries)):
            start = perf_counter_ns()
            run([*command, *args], check=True, stdout=DEVNULL)
            timings[label].append((perf_counter_ns() - start) / 1_000_000)

    for label, results in timings.items():
        print(f"{label:>17}  {median(results):8.3f} ms")


def expected_output(rounds):
    state = 12345
    total = 0
    for _ in range(rounds):
        state = state * 48271 % 2147483647
        total += state % 97
    return f"{total}\n".encode()


def main():
    with TemporaryDirectory(prefix="vanta-benchmark-") as temporary:
        directory = Path(temporary)
        target = directory / "target"
        run(["cargo", "build", "--release", "--locked", "--target-dir", target], cwd=ROOT, check=True)
        vanta = target / "release" / "vanta"
        native = directory / "vanta-kernel"
        rust = directory / "rust-kernel"
        rust_source = directory / "kernel.rs"
        rust_source.write_text(BASELINE, encoding="utf-8")
        run([vanta, "build", SOURCE, "-o", native], check=True)
        run([
            "rustc", "--edition=2024", "-O", "-C", "lto=fat", "-C", "codegen-units=1",
            "-C", "target-cpu=native", "-C", "panic=abort", rust_source, "-o", rust,
        ], check=True)

        # The interpreter supplies an additional independent parity check at the smaller size.
        compare({"Vanta interpreter": [vanta, "run", SOURCE], "Vanta native": [native], "Rust native": [rust]}, 200_000, expected_output(200_000))
        compare({"Vanta native": [native], "Rust native": [rust]}, 20_000_000, expected_output(20_000_000))


if __name__ == "__main__":
    main()
