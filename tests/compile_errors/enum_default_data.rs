#[derive(Default)]
enum E { A, #[default] B(u32) }
fn main() {}
