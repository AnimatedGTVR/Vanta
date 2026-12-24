fn make() -> &'static str { let s = String::from("temporary"); &s }
fn main() { println!("{}", make()); }
