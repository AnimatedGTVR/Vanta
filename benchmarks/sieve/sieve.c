#include <stdio.h>
#include <stdbool.h>
#include <stddef.h>
#define N 20000000
static bool composite[N];
int main(void) {
    int count = 0;
    for (size_t i = 2; i < N; i++) {
        if (!composite[i]) {
            count++;
            for (size_t j = i * i; j < N; j += i) composite[j] = true;
        }
    }
    printf("%d\n", count);
    return 0;
}
