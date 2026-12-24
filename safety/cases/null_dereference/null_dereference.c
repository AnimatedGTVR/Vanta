#include <stdio.h>
#include <stddef.h>
static int *find(int key) { static int ten = 10; return key == 1 ? &ten : NULL; }
int main(void) { int *v = find(2); printf("%d\n", *v); return 0; }
