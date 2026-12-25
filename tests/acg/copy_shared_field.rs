struct Gen<'a> {
    name: &'a str,
    n: usize,
}
impl Gen<'_> {
    fn emit(&mut self, name: &str) {
        self.n += name.len();
    }
    fn run(&mut self) {
        self.emit(&self.name);
    }
}
fn main() {
    let mut g = Gen { name: "foo", n: 0 };
    g.run();
    println!("{}", g.n);
}
