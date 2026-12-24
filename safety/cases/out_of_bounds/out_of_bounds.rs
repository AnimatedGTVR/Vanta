fn main() { let data = [1, 2, 3, 4]; let i = std::hint::black_box(4); println!("{}", data[i]); }
