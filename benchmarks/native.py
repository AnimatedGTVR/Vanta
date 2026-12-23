"""Compare a checked integer kernel across Vanta, Rust, and optionally Blood."""

from argparse import ArgumentParser
from os import environ
from pathlib import Path
from shutil import which
from statistics import median
from subprocess import check_output, run, DEVNULL
from tempfile import TemporaryDirectory
from time import perf_counter_ns


ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "examples" / "native_kernel.vanta"
BLOOD_SOURCE = ROOT / "benchmarks" / "blood_kernel.blood"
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
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("--blood", nargs="?", const="blood", metavar="COMPILER")
    arguments = parser.parse_args()
    compiler = which(arguments.blood) if arguments.blood else None
    if arguments.blood and compiler is None:
        parser.error(f"Blood compiler executable not found: {arguments.blood}")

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

        native_commands = {"Vanta native": [native], "Rust native": [rust]}
        if compiler:
            compiler = Path(compiler).resolve()
            project = directory / "kernel"
            blood = directory / "blood-kernel"
            run([compiler, "--version"], check=True)
            run([compiler, "new", "kernel"], cwd=directory, check=True)
            (project / "main.blood").write_bytes(BLOOD_SOURCE.read_bytes())
            run(
                [compiler, "build", "--release", "kernel.main", "-o", blood],
                cwd=project,
                env={**environ, "BLOOD_CPU": "native"},
                check=True,
            )
            native_commands["Blood native"] = [blood]

        for label, command in native_commands.items():
            overflow = run([*command, "1", "9223372036854775807"], stdout=DEVNULL, stderr=DEVNULL)
            if overflow.returncode == 0:
                raise RuntimeError(f"{label} accepted an overflowing multiplication")

        # The interpreter supplies an additional independent parity check at the smaller size.
        compare({"Vanta interpreter": [vanta, "run", SOURCE], **native_commands}, 200_000, expected_output(200_000))
        compare(native_commands, 20_000_000, expected_output(20_000_000))


if __name__ == "__main__":
    main()
