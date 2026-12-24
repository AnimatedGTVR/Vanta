#include <iostream>
#include <optional>
static std::optional<int> find(int key) { if (key == 1) return 10; return std::nullopt; }
int main() { std::optional<int> v = find(2); std::cout << *v << "\n"; return 0; }
