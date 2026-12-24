#include <stdio.h>
int main(void) { int data[4] = {1, 2, 3, 4}; volatile int i = 4; printf("%d\n", data[i]); return 0; }
