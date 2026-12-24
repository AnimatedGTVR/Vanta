fn main() { let x: i32; if std::hint::black_box(false) { x = 1; } println!("{}", x); }
