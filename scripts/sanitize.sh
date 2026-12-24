#!/usr/bin/env bash
# Builds every program in tests/compiler/run and examples/ with
# AddressSanitizer, UndefinedBehaviorSanitizer and leak detection, and checks
# that each runs cleanly with the expected output. Linux, gcc or clang.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
vanta="${VANTA:-$root/target/debug/vanta}"
cc="${CC:-gcc}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failed=0
check() { # name, c file, expected stdout file or "", expected exit code, [run dir]
    local name="$1" c="$2" expected="$3" want="$4" dir="${5:-$work}"
    local args=() input=/dev/null
    [ -f "$dir/args.txt" ] && mapfile -t args < "$dir/args.txt"
    [ -f "$dir/stdin.txt" ] && input="$dir/stdin.txt"
    "$cc" -std=gnu11 -fno-strict-aliasing -fopenmp-simd -w -g -O1 -fsanitize=address,undefined -fno-sanitize-recover=undefined \
        -I"$root/runtime" "$c" "$root/runtime/vanta_rt.c" -lm -pthread -o "$work/$name"
    set +e
    (cd "$dir" && ASAN_OPTIONS=detect_leaks=1 "$work/$name" "${args[@]}" < "$input" > "$work/$name.out" 2> "$work/$name.err")
    local code=$?
    set -e
    if grep -q -E 'ERROR: (Address|Leak)Sanitizer|runtime error' "$work/$name.err"; then
        echo "FAIL $name: sanitizer report"; head -30 "$work/$name.err"; failed=1
    elif [ "$code" != "$want" ]; then
        echo "FAIL $name: exit $code, expected $want"; head -10 "$work/$name.err"; failed=1
    elif [ -n "$expected" ] && ! diff -q "$work/$name.out" "$expected" > /dev/null; then
        echo "FAIL $name: output differs"; diff "$work/$name.out" "$expected" | head -10; failed=1
    else
        echo "ok   $name"
    fi
}
for f in "$root"/tests/compiler/run/*.va; do
    name="run_$(basename "$f" .va)"
    mkdir -p "$work/$name.d" && cp "$f" "$work/$name.d/"
    (cd "$work/$name.d" && "$vanta" build --quiet --emit-c "$(basename "$f")")
    grep '^//> ' "$f" | sed 's|^//> ||' > "$work/$name.expected" || true
    want="$(grep -o '^//? exit [0-9]*' "$f" | awk '{print $3}' || true)"
    check "$name" "$work/$name.d/build/"*/debug/"$(basename "$f" .va).c" "$work/$name.expected" "${want:-0}"
done
for d in "$root"/examples/*/; do
    e="$(basename "$d")"
    [ -f "$d/host/host.c" ] && continue
    cp -r "$d" "$work/ex_$e"
    rm -rf "$work/ex_$e/build"
    (cd "$work/ex_$e" && "$vanta" build --quiet --emit-c)
    check "example_$e" "$work/ex_$e/build/"*/debug/"$e.c" "$d/expected_output.txt" 0 "$work/ex_$e"
done
exit $failed
