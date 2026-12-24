#include <cstddef>
#include <iostream>
#include <vector>
int main() {
    const std::size_t n = 20000000;
    std::vector<unsigned char> composite(n, 0);
    int count = 0;
    for (std::size_t i = 2; i < n; i++) {
        if (!composite[i]) {
            count++;
            for (std::size_t j = i * i; j < n; j += i) composite[j] = 1;
        }
    }
    std::cout << count << "\n";
    return 0;
}
