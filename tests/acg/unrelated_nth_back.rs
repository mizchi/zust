struct Other;
impl Other {
    fn nth_back(&mut self, n: usize) -> usize {
        n
    }
}
struct X {
    names: Vec<String>,
}
impl X {
    fn get(&self, n: usize) -> Option<&str> {
        self.names.iter().nth_back(n).map(|s| s.as_str())
    }
}
fn main() {
    println!("{}", Other.nth_back(4));
    let x = X {
        names: vec![String::from("foo"), String::from("bar")],
    };
    println!("{:?}", x.get(1));
}
