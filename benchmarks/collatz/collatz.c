#include <stdio.h>
#include <stdint.h>
int main(void) {
    uint64_t best = 0, best_len = 0;
    for (uint64_t n = 1; n < 3000000; n++) {
        uint64_t x = n, len = 1;
        while (x != 1) { x = (x % 2 == 0) ? x / 2 : 3 * x + 1; len++; }
        if (len > best_len) { best_len = len; best = n; }
    }
    printf("%llu\n%llu\n", (unsigned long long)best, (unsigned long long)best_len);
    return 0;
}
