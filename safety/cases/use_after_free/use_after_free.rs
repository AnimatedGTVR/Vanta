fn consume(_s: String) {}
fn main() { let s = String::from("hello"); consume(s); println!("{}", s); }
