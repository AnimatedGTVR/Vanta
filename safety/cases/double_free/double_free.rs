fn release(_s: String) {}
fn main() { let s = String::from("hello"); release(s); release(s); }
