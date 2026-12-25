struct Wrapped<T>(T);

trait Compare<T> {
    fn compare(&self, t: T) -> u8;
    fn other(&self, t: T) -> u8;
}

impl<'a, 'b> Compare<&'b str> for &'a str {
    fn compare(&self, _: &'b str) -> u8 { 1 }
    fn other(&self, t: &'b str) -> u8 { self.compare(Wrapped(t)) }
}

impl<'a, 'b> Compare<Wrapped<&'b str>> for &'a str {
    fn compare(&self, _: Wrapped<&'b str>) -> u8 { 2 }
    fn other(&self, t: Wrapped<&'b str>) -> u8 { self.compare(t.0) }
}

fn main() {
    println!("{} {} {} {}", "x".compare("a"), "x".compare(Wrapped("a")),
        "x".other("b"), "x".other(Wrapped("b")));
}
