#include <stdio.h>
#include <stdint.h>
int main(void) {
    const int size = 4000;
    int64_t inside = 0;
    for (int py = 0; py < size; py++) {
        double ci = (double)py * 2.5 / (double)size - 1.25;
        for (int px = 0; px < size; px++) {
            double cr = (double)px * 2.5 / (double)size - 2.0;
            double zr = 0, zi = 0;
            int k = 0;
            while (k < 100 && zr * zr + zi * zi <= 4.0) {
                double t = zr * zr - zi * zi + cr;
                zi = 2.0 * zr * zi + ci;
                zr = t;
                k++;
            }
            if (k == 100) inside++;
        }
    }
    printf("%lld\n", (long long)inside);
    return 0;
}
