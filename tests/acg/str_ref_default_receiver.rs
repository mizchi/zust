trait Partial {
    fn supported() -> bool;
    fn is_partial(&self) -> bool {
        Self::supported()
    }
}
impl Partial for &str {
    fn supported() -> bool {
        false
    }
}
impl Partial for str {
    fn supported() -> bool {
        true
    }
}
fn run<I: Partial>(input: &I) -> bool {
    input.is_partial()
}
fn main() {
    println!("{}", run(&"hello"));
    println!("{}", <str as Partial>::is_partial("hello"));
}
