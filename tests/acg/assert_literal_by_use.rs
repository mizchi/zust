// #305: an integer literal in `assert!` / `debug_assert!` is typed by its use, as outside the macro:
// `debug_assert!((1..=4).contains(&n))` with `n: usize` (base64), and `assert_eq!(Some(1), s.len())` (regex-syntax)
struct Seq;
impl Seq {
    fn len(&self) -> Option<usize> { Some(1) }
}
fn main() {
    let n = 3usize;
    debug_assert!((1..=4).contains(&n));
    assert!((2..9).contains(&(n + 1)), "n = {}", n);
    assert_eq!(Some(1), Seq.len());
    println!("{} {}", (1..=4).contains(&n), Some(1) == Seq.len());
}
