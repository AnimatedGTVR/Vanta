fn main() {
    let mut counter: i64 = 0;
    let a = std::thread::spawn(|| { for _ in 0..1000000 { counter += 1; } });
    let b = std::thread::spawn(|| { for _ in 0..1000000 { counter += 1; } });
    a.join().unwrap();
    b.join().unwrap();
    println!("{}", counter);
}
