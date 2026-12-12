fn f(x: u8, b: &[u8]) -> usize {
    let r = match x {
        0 => &[],
        1 => &[1, 2],
        _ => b,
    };
    r.len()
}
fn main() { println!("{}", f(0, &[4])); }
