#include <stdio.h>
#include <stdint.h>
int main(void) { volatile int64_t big = 300; uint8_t small = (uint8_t)big; printf("%u\n", small); return 0; }
