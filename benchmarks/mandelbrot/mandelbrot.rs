fn main() {
    let size = 4000;
    let mut inside: i64 = 0;
    for py in 0..size {
        let ci = py as f64 * 2.5 / size as f64 - 1.25;
        for px in 0..size {
            let cr = px as f64 * 2.5 / size as f64 - 2.0;
            let (mut zr, mut zi) = (0.0f64, 0.0f64);
            let mut k = 0;
            while k < 100 && zr * zr + zi * zi <= 4.0 {
                let t = zr * zr - zi * zi + cr;
                zi = 2.0 * zr * zi + ci;
                zr = t;
                k += 1;
            }
            if k == 100 { inside += 1; }
        }
    }
    println!("{}", inside);
}
