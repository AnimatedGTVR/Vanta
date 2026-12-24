#include <iostream>
#include <string>
#include <utility>
static void consume(std::string s) { (void)s; }
int main() { std::string s = "hello"; consume(std::move(s)); std::cout << s << "\n"; return 0; }
