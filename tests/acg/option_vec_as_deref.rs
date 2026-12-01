// `Option<Vec<T>>::as_deref()` / `as_deref_mut()`: the Vec's slice (regex-syntax's `literals`)
struct Seq {
    literals: Option<Vec<u8>>,
}
impl Seq {
    fn literals(&self) -> Option<&[u8]> {
        self.literals.as_deref()
    }
}
fn main() {
    let mut s = Seq { literals: Some(vec![1, 2, 3]) };
    println!("{:?}", s.literals());
    if let Some(x) = s.literals.as_deref_mut() {
        x[0] = 9;
    }
    let n: Option<Vec<u8>> = None;
    let name: Option<String> = Some("a".to_string());
    println!("{:?} {:?} {:?}", s.literals(), n.as_deref(), name.as_deref());
}
