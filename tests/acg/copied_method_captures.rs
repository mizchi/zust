fn cold_branch<F: FnOnce() -> T, T>(f: F) -> T {
    f()
}
#[derive(Clone, Copy)]
struct Position<'a> {
    text: &'a str,
    start: usize,
}
impl<'a> Position<'a> {
    fn advance(self, n: usize) -> Self {
        Self {
            text: self.text,
            start: self.start + n,
        }
    }
    fn tail(self) -> &'a str {
        &self.text[self.start..]
    }
}
fn tail(input: &str) -> &str {
    let cursor = Position {
        text: input,
        start: 1,
    };
    cold_branch(|| {
        let pos = cursor.advance(1);
        pos.tail()
    })
}
fn main() {
    let input = String::from("ABCDE");
    println!("{}", tail(&input));
}
