#!/usr/bin/env python3
"""Extract ```vanta blocks from docs/*.md and verify them with the compiler.

Markers (an HTML comment on the line(s) directly before the fence):
  <!-- fails -->   the block must fail; the following ```text block must equal
                   the compiler's stderr (diagnostics only, --color=never -q).
  <!-- run -->     the block is run; the following ```text block must equal stdout.
  <!-- skip -->    not checked (used only for grammar/pseudo-code, never for Vanta code).
Blocks without `func main` are wrapped: item-only blocks get a main appended,
statement blocks are put inside main. `use std.io` is added when missing.
"""
import os, re, subprocess, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
V = os.environ.get("VANTA", os.path.join(ROOT, "target", "debug", "vanta"))
OUT = os.path.join(ROOT, "target", "doc-snippets")
os.makedirs(OUT, exist_ok=True)
ITEM = re.compile(r"^(public |private |internal )?(func|type|enum|interface|impl|const|var|alias|use|module|test|extern|export|compile|assert|unsafe func|///)\b")

def wrap(code):
    lines = [l for l in code.splitlines() if l.strip() and not l.strip().startswith(("//", "/*"))]
    has_use_io = re.search(r"^use std\.io\b", code, re.M)
    if "func main" in code:
        body = code
    elif lines and ITEM.match(lines[0]):
        body = code + "\n\nfunc main() -> i32 [\n    return 0\n]\n"
    else:
        uses = [l for l in code.splitlines() if l.startswith("use ")]
        rest = [l for l in code.splitlines() if not l.startswith("use ")]
        body = "\n".join(uses) + "\nfunc main() -> i32 [\n" + "\n".join("    " + l for l in rest) + "\n    return 0\n]\n"
        has_use_io = has_use_io or uses and any("std.io" in u for u in uses)
    if not has_use_io and "io." in body:
        body = "use std.io\n" + body
    return body

def main():
    files = sys.argv[1:]
    total = bad = 0
    for path in files:
        text = open(path).read()
        fills = []
        blocks = list(re.finditer(r"((?:<!-- (?:fails|run|skip|warns) -->\n)?)```vanta\n(.*?)```\n(?:\n?```text\n(.*?)```)?", text, re.S))
        for i, m in enumerate(blocks):
            marker, code, expected = m.group(1).strip(), m.group(2), m.group(3)
            if marker == "<!-- skip -->":
                continue
            total += 1
            name = f"{os.path.basename(path)[:-3]}_{i:03d}"
            src = os.path.join(OUT, name + ".va")
            open(src, "w").write(wrap(code))
            line = text[:m.start()].count("\n") + 1
            if marker == "<!-- run -->":
                p = subprocess.run([V, "--color=never", "-q", "run", src], capture_output=True, text=True, cwd=OUT)
                got = p.stdout + p.stderr.replace(src, "/path/to/main.va")
                ok = expected is not None and got == expected
            elif marker == "<!-- warns -->":
                p = subprocess.run([V, "--color=never", "check", src], capture_output=True, text=True, cwd=OUT)
                got = "\n".join(l for l in p.stderr.splitlines() if not re.match(r"^ {0,12}(Checking|Finished|Resolving|VANTA) ", l)).strip() + "\n"
                got = got.replace(name + ".va", "example.va")
                ok = p.returncode == 0 and (expected is None or got.rstrip() == expected.rstrip())
            elif marker == "<!-- fails -->":
                p = subprocess.run([V, "--color=never", "-q", "check", src], capture_output=True, text=True, cwd=OUT)
                got = p.stderr.replace(name + ".va", "example.va")
                got = re.sub(r"error: could not compile.*\n", "", got)
                ok = p.returncode != 0 and (expected is None or got.rstrip() == expected.rstrip())
            else:
                p = subprocess.run([V, "--color=never", "-q", "check", src], capture_output=True, text=True, cwd=OUT)
                got = p.stderr
                ok = p.returncode == 0
            if expected == "FILL\n" or (os.environ.get("REFILL") and not ok and marker in ("<!-- fails -->", "<!-- warns -->") and expected is not None and p.returncode == (0 if marker == "<!-- warns -->" else 1)):
                fills.append((m.start(3), m.end(3), got.rstrip() + "\n"))
                continue
            if not ok:
                bad += 1
                print(f"FAIL {path}:{line} ({name}) marker={marker or 'check'}")
                print(got[:3000])
                if expected is not None and marker:
                    print("--- expected ---")
                    print(expected[:1500])
        if fills:
            for a, b, g in reversed(fills):
                text = text[:a] + g + text[b:]
            open(path, "w").write(text)
            print(f"filled {len(fills)} blocks in {path}")
    print(f"{total} blocks, {bad} failed")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
