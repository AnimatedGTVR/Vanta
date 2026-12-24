#include <iostream>
#include <thread>
static long counter = 0;
static void bump() { for (int i = 0; i < 1000000; i++) counter++; }
int main() { std::thread a(bump), b(bump); a.join(); b.join(); std::cout << counter << "\n"; return 0; }
