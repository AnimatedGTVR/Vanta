fn find(key: i32) -> Option<i32> { if key == 1 { Some(10) } else { None } }
fn main() { let v: i32 = find(2); println!("{}", v); }
