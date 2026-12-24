fn main() { let mut x: i32 = 2147483600; for _ in 0..std::hint::black_box(100) { x += 1; } println!("{}", x); }
