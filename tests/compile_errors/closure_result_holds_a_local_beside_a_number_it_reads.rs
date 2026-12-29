// The closure only reads `b` as a number, but what it returns holds the local `d`.
struct Part<'a> {
    b: &'a u32,
    n: u32,
}
fn part<'a>(b: &'a u32, n: u32) -> Part<'a> {
    Part { b, n }
}
fn parts<'a>() -> Vec<Part<'a>> {
    let d = 3u32;
    let at = vec![0u32, 1];
    at.iter().map(|b| part(&d, 1 - b)).collect()
}
fn main() {
    let p = parts();
    println!("{} {}", p[0].b, p[0].n);
}
