#include <cstdint>
#include <iostream>
static std::int64_t fib(std::int64_t n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
int main() { std::cout << fib(42) << "\n"; return 0; }
