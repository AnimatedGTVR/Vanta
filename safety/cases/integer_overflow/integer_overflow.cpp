#include <stdio.h>
int main(void) { int x = 2147483600; for (volatile int i = 0; i < 100; i++) x += 1; printf("%d\n", x); return 0; }
