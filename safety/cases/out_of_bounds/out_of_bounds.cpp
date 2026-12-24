#include <array>
#include <iostream>
int main() { std::array<int, 4> data{1, 2, 3, 4}; volatile int i = 4; std::cout << data[i] << "\n"; return 0; }
