#include <iostream>
#include <vector>
int main() { std::vector<int> v{1, 2, 3}; for (int x : v) { v.push_back(x); } std::cout << v.size() << "\n"; return 0; }
