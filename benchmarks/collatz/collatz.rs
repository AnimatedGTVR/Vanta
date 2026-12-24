fn main() {
    let (mut best, mut best_len) = (0u64, 0u64);
    for n in 1..3_000_000u64 {
        let (mut x, mut len) = (n, 1u64);
        while x != 1 { x = if x % 2 == 0 { x / 2 } else { 3 * x + 1 }; len += 1; }
        if len > best_len { best_len = len; best = n; }
    }
    println!("{}\n{}", best, best_len);
}
