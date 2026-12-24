fn main() {
    const N: usize = 20_000_000;
    let mut composite = vec![false; N];
    let mut count = 0;
    let mut i = 2;
    while i < N {
        if !composite[i] {
            count += 1;
            let mut j = i * i;
            while j < N {
                composite[j] = true;
                j += i;
            }
        }
        i += 1;
    }
    println!("{}", count);
}
