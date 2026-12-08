fn f<'a>(v: &'a [u8], a: &'a str) -> Option<&'a &'a str> {
    let b = a;
    let mut it = v.iter().map(|_| &b);
    it.next()
}
fn main() { println!("{:?}", f(&[1], "ab")); }
