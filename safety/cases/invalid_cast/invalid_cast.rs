fn main() { let big: i64 = std::hint::black_box(300); let small = big as u8; println!("{}", small); }
