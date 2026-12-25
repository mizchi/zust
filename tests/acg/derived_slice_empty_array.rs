#[derive(PartialEq)]
enum Val {
    I32,
    I64,
}
fn valid(a: &[Val], b: &[Val]) -> bool {
    a != [Val::I32] || b != []
}
fn main() {
    println!(
        "{} {}",
        valid(&[Val::I32], &[]),
        valid(&[Val::I32], &[Val::I64])
    );
}
