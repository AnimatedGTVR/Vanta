/* A hosted C program that links the freestanding object, to show it working:
 *   vanta build
 *   cc host/host.c build/x86_64-freestanding/debug/freestanding.o -o host/host && ./host/host
 */
#include <stdint.h>
#include <stdio.h>
#include <string.h>

uint16_t fletcher16(const uint8_t *data, size_t len);
uint32_t popcount32(uint32_t value);

int main(void) {
    const char *text = "abcde";
    printf("%u\n", fletcher16((const uint8_t *)text, strlen(text)));
    printf("%u\n", popcount32(0xF0F0F0F0u));
    return 0;
}
