// `column!()` after the names of the items of its fn's body, on their line: the column as written
fn main() {
    const A: u8 = 1; let r = A; println!("{} {}", r, column!());
    struct T(u8); let r = (T(1), T(2)); println!("{} {}", r.0 .0 + r.1 .0, column!());
    fn f(t: &T) -> u8 { t.0 } println!("{} {}", f(&T(f(&T(A)))), column!()); println!("{}", column!());
}
