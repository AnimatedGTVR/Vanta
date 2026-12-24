#include <memory>
int main() { int *p = new int(1); std::unique_ptr<int> a(p); std::unique_ptr<int> b(p); return 0; }
