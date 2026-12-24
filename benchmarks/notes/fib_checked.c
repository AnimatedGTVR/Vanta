#include <stdio.h>
#include <stdint.h>
#include <stdlib.h>
static inline int64_t add(int64_t a, int64_t b) { int64_t r; if (__builtin_add_overflow(a, b, &r)) abort(); return r; }
static int64_t fib(int64_t n) { if (n < 2) return n; return add(fib(n - 1), fib(n - 2)); }
int main(void) { printf("%lld\n", (long long)fib(42)); return 0; }
