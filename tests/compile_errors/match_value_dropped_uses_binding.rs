// A statement discards the `match`'s value, whose `Drop` uses what the arm's binding owned (rustc's E0597)
struct Shown<'a>(&'a str);
impl Drop for Shown<'_> {
    fn drop(&mut self) {
        println!("{}", self.0);
    }
}

fn main() {
    match Some(String::from("a")) {
        Some(s) => Shown(&s),
        None => Shown(""),
    };
}
