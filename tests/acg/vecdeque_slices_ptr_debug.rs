use std::collections::VecDeque;
fn main() {
    let mut d = VecDeque::new();
    d.push_back(3);
    let (a, b) = d.as_slices();
    let x = 5;
    let p = &x as *const i32;
    println!("{} {}", a.len() + b.len(), format!("{:?}", p).starts_with("0x"));
}
