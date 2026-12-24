#include <stdio.h>
int main(void) { int x; volatile int never = 0; if (never) x = 1; printf("%d\n", x); return 0; }
