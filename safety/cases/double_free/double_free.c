#include <stdlib.h>
int main(void) { char *s = malloc(16); free(s); free(s); return 0; }
