#include <stdio.h>
static const char *make(void) { char s[16] = "temporary"; const char *p = s; return p; }
int main(void) { printf("%s\n", make()); return 0; }
