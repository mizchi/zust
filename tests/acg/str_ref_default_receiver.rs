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

trait Read {
    type Output;
    fn read(&self) -> Self::Output;
    fn via_default(&self) -> Self::Output {
        self.read()
    }
}
impl Read for &str {
    type Output = &'static str;
    fn read(&self) -> Self::Output {
        "reference"
    }
}
impl Read for str {
    type Output = usize;
    fn read(&self) -> Self::Output {
        self.len()
    }
}

fn main() {
    println!("{}", run(&"hello"));
    println!("{}", <str as Partial>::is_partial("hello"));
    let x: &str = Read::via_default(&"hello");
    let y: usize = Read::via_default("hello");
    println!("{x} {y}");
}
