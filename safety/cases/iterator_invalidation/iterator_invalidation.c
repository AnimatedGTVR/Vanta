#include <stdio.h>
#include <stdlib.h>
#include <string.h>
int main(void) {
    size_t cap = 4, len = 3; char *s = malloc(cap); memcpy(s, "abc", 3);
    for (char *p = s; p < s + len; p++) { if (len == cap) { cap *= 2; s = realloc(s, cap); } s[len++] = 'x'; if (len > 64) break; }
    printf("%.*s\n", (int)len, s); free(s); return 0;
}
