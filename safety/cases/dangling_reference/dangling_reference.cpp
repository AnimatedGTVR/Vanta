#include <iostream>
#include <string>
#include <string_view>
static std::string_view make() { std::string s = "temporary string that is heap allocated"; return s; }
int main() { std::cout << make() << "\n"; return 0; }
