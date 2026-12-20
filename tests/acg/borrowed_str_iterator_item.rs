fn f(s: &str) -> (String, usize) {
    let mut first = "";
    let mut it = s.lines();
    for x in &mut it {
        first = x;
        break;
    }
    let mut n = 0;
    for _ in &mut it {
        n += 1;
    }
    (first.to_string(), n)
}
fn main() {
    println!("{:?}", f("ab\ncd ef,gh"));
}
