// A labeled loop inside a loop of a small constant count, which -O unrolls: every copy of the body has the label
fn main() {
    let mut s = 0;
    for a in 0..3 {
        'inner: for b in 0..3 {
            if b == 1 {
                continue 'inner;
            }
            s += a * 10 + b;
        }
    }
    let mut t = 0;
    'outer: for a in 0..4 {
        for b in 0..2 {
            if a == 2 {
                continue 'outer;
            }
            if a == 3 {
                break 'outer;
            }
            t += b + 1;
        }
    }
    println!("{} {}", s, t);
}
