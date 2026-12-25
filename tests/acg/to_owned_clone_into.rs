struct Size(usize);
impl ToOwned for Size {
    type Owned = Size;
    fn to_owned(&self) -> Size {
        Size(self.0)
    }
}
fn main() {
    let s = String::from("山");
    let mut out = String::from("a much longer string");
    let p = out.as_ptr();
    let r = &s;
    r.clone_into(&mut out);
    println!("{} {} {}", out, s, out.as_ptr() == p);
    "str".clone_into(&mut out);
    println!("{}", out);
    let mut n = Size(0);
    Size(42).clone_into(&mut n);
    println!("{}", n.0);
}
