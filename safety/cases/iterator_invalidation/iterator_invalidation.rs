fn main() { let mut s = String::from("abc"); for _c in s.chars() { s.push('x'); } println!("{}", s); }
