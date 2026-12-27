// The closure reads `b` as a number, and what it returns holds `b` as well: the items borrow `at`.
struct Part<'a> {
    b: &'a u32,
    n: u32,
}
fn part<'a>(b: &'a u32, n: u32) -> Part<'a> {
    Part { b, n }
}
fn parts<'a>() -> Vec<Part<'a>> {
    let at = vec![0u32, 1];
    at.iter().map(|b| part(b, 1 - b)).collect()
}
fn main() {
    let p = parts();
    println!("{} {}", p[0].b, p[0].n);
}
