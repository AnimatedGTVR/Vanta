#!/usr/bin/env python3
"""Reproducible benchmarks: Vanta against C, C++, Rust, Go, Zig and C3.

Every program in a benchmark directory is built with its toolchain's usual
optimized settings, its output is checked against the C version, and it is
run several times; the table reports the median and the minimum wall time.
Languages whose toolchain is not installed are listed as skipped, never
estimated. Results are written to benchmarks/results/ together with the
machine and toolchain versions so they can be compared and reproduced.

    python3 benchmarks/run.py                 # all benchmarks, 5 runs each
    python3 benchmarks/run.py --runs 10 fib   # one benchmark, 10 runs
"""

import argparse
import datetime
import json
import os
import platform
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent
REPO = ROOT.parent
EXE = ".exe" if os.name == "nt" else ""


def find_vanta():
    """VANTA, else the newest binary in target/, else `vanta` on PATH."""
    if os.environ.get("VANTA"):
        return os.environ["VANTA"]
    built = [p for p in (REPO / "target" / "release" / f"vanta{EXE}", REPO / "target" / "debug" / f"vanta{EXE}") if p.is_file()]
    if built:
        return str(max(built, key=lambda p: p.stat().st_mtime))
    return shutil.which("vanta")


def version(cmd):
    try:
        out = subprocess.run(cmd, capture_output=True, text=True, timeout=30)
        return (out.stdout or out.stderr).strip().splitlines()[0]
    except (OSError, IndexError, subprocess.TimeoutExpired):
        return None


def toolchains():
    cc = os.environ.get("CC") or shutil.which("gcc") or shutil.which("clang")
    cxx = os.environ.get("CXX") or shutil.which("g++") or shutil.which("clang++")
    vanta = find_vanta()
    tc = {}
    if vanta:
        tc["vanta"] = {"ext": "va", "version": version([vanta, "version"]), "cmd": vanta}
    if cc:
        tc["c"] = {"ext": "c", "version": version([cc, "--version"]), "cmd": cc}
    if cxx:
        tc["cpp"] = {"ext": "cpp", "version": version([cxx, "--version"]), "cmd": cxx}
    if shutil.which("rustc"):
        tc["rust"] = {"ext": "rs", "version": version(["rustc", "--version"]), "cmd": "rustc"}
    if shutil.which("go"):
        tc["go"] = {"ext": "go", "version": version(["go", "version"]), "cmd": "go"}
    if shutil.which("zig"):
        tc["zig"] = {"ext": "zig", "version": version(["zig", "version"]), "cmd": "zig"}
    if shutil.which("c3c"):
        tc["c3"] = {"ext": "c3", "version": version(["c3c", "--version"]), "cmd": "c3c"}
    return tc


def build(lang, tc, src, out_dir):
    out = out_dir / f"{src.stem}-{lang}{EXE}"
    cmd = tc["cmd"]
    if lang == "vanta":
        r = subprocess.run([cmd, "build", "--release", "--quiet", str(src)], capture_output=True, text=True)
        if r.returncode != 0:
            raise RuntimeError(r.stderr)
        built = src.parent / "build"
        artifact = next(built.rglob(f"release/{src.stem}{EXE}"))
        shutil.copy(artifact, out)
        shutil.rmtree(built, ignore_errors=True)
        return out
    commands = {
        "c": [cmd, "-O3", "-flto", "-o", str(out), str(src), "-lm"],
        "cpp": [cmd, "-O3", "-flto", "-std=c++17", "-o", str(out), str(src)],
        "rust": [cmd, "-C", "opt-level=3", "-C", "codegen-units=1", "-C", "lto=fat", "-C", "panic=abort", "-o", str(out), str(src)],
        "go": [cmd, "build", "-o", str(out), str(src)],
        "zig": [cmd, "build-exe", "-OReleaseFast", f"-femit-bin={out}", str(src)],
        "c3": [cmd, "compile", "-O3", "-o", str(out), str(src)],
    }
    env = dict(os.environ, GO111MODULE="off") if lang == "go" else None
    r = subprocess.run(commands[lang], capture_output=True, text=True, env=env, cwd=out_dir)
    if r.returncode != 0:
        raise RuntimeError(r.stderr)
    return out


def normalize(text):
    """Compares outputs numerically to 9 significant digits (float printing differs)."""
    words = []
    for w in text.split():
        try:
            words.append(str(int(w)))
        except ValueError:
            try:
                words.append(f"{float(w):.9g}")
            except ValueError:
                words.append(w)
    return " ".join(words)


def measure(exe, runs):
    times, output = [], None
    for _ in range(runs):
        start = time.perf_counter()
        r = subprocess.run([str(exe)], capture_output=True, text=True)
        times.append(time.perf_counter() - start)
        if r.returncode != 0:
            raise RuntimeError(f"exit {r.returncode}: {r.stderr.strip()}")
        output = r.stdout
    return times, output


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("benchmarks", nargs="*", help="benchmark names (default: all)")
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--out", default=str(ROOT / "results"))
    args = ap.parse_args()

    tc = toolchains()
    if "vanta" not in tc:
        sys.exit("vanta not found: build it with `cargo build --release` first")
    names = args.benchmarks or sorted(p.name for p in ROOT.iterdir() if p.is_dir() and (p / f"{p.name}.va").is_file())
    work = ROOT / ".work"
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir()
    langs = ["vanta", "c", "cpp", "rust", "go", "zig", "c3"]
    results = {}
    for name in names:
        results[name] = {}
        expected = None
        for lang in langs:
            src = ROOT / name / f"{name}.{ {'vanta': 'va', 'c': 'c', 'cpp': 'cpp', 'rust': 'rs', 'go': 'go', 'zig': 'zig', 'c3': 'c3'}[lang] }"
            if not src.is_file():
                continue
            if lang not in tc:
                results[name][lang] = {"status": "skipped", "reason": "toolchain not installed"}
                continue
            try:
                exe = build(lang, tc[lang], src, work)
                times, out = measure(exe, args.runs)
            except (RuntimeError, StopIteration) as e:
                results[name][lang] = {"status": "failed", "reason": str(e)[:500]}
                print(f"  {name:<12} {lang:<6} FAILED: {str(e).strip()[:200]}", file=sys.stderr)
                continue
            norm = normalize(out)
            if lang == "c":
                expected = norm
            ok = expected is None or norm == expected
            results[name][lang] = {"status": "ok" if ok else "wrong-output", "median_s": statistics.median(times), "min_s": min(times), "runs": len(times), "output": out.strip()}
            print(f"  {name:<12} {lang:<6} median {statistics.median(times):8.3f}s   min {min(times):8.3f}s{'' if ok else '   OUTPUT DIFFERS'}", file=sys.stderr)
        # The C output is the reference; check the languages measured before C.
        for lang, r in results[name].items():
            if r.get("status") == "ok" and expected is not None and normalize(r["output"]) != expected:
                r["status"] = "wrong-output"

    meta = {
        "date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d %H:%M UTC"),
        "machine": {"os": platform.platform(), "cpu": cpu_name(), "cores": os.cpu_count()},
        "runs": args.runs,
        "toolchains": {k: v["version"] for k, v in tc.items()},
        "missing": [l for l in langs if l not in tc],
    }
    out_dir = Path(args.out)
    out_dir.mkdir(parents=True, exist_ok=True)
    stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    (out_dir / f"{stamp}.json").write_text(json.dumps({"meta": meta, "results": results}, indent=2) + "\n")
    md = markdown(meta, results, langs)
    (out_dir / f"{stamp}.md").write_text(md)
    print(md)
    shutil.rmtree(work, ignore_errors=True)


def cpu_name():
    try:
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith("model name"):
                return line.split(":", 1)[1].strip()
    except OSError:
        pass
    return platform.processor() or "unknown"


def markdown(meta, results, langs):
    shown = [l for l in langs if any(l in r for r in results.values())]
    lines = [
        f"Measured {meta['date']} on {meta['machine']['cpu']} ({meta['machine']['cores']} threads), {meta['machine']['os']}.",
        f"Median of {meta['runs']} runs (wall time, seconds; lower is better). Every output was checked against the C version.",
        "",
        "| benchmark | " + " | ".join(shown) + " |",
        "|---" * (len(shown) + 1) + "|",
    ]
    for name, r in results.items():
        cells = []
        for l in shown:
            x = r.get(l)
            if x is None:
                cells.append("–")
            elif x["status"] == "ok":
                cells.append(f"{x['median_s']:.3f}")
            else:
                cells.append(x["status"])
        lines.append(f"| {name} | " + " | ".join(cells) + " |")
    lines.append("")
    lines.append("Toolchains:")
    for k, v in meta["toolchains"].items():
        lines.append(f"- {k}: {v}")
    if meta["missing"]:
        lines.append(f"- not installed (not measured): {', '.join(meta['missing'])}")
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    main()
