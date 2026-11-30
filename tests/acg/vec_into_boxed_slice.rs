// `Vec<T>: Into<Box<[T]>>` and `String: Into<Box<str>>` (std's From impls): a bound of them, and `.into()` to them
// (regex-syntax's `Literal::new<B: Into<Box<[u8]>>>(bytes: B)`)
struct Lit(Box<[u8]>);
impl Lit {
    fn new<B: Into<Box<[u8]>>>(bytes: B) -> Lit { Lit(bytes.into()) }
}
fn name<S: Into<Box<str>>>(s: S) -> Box<str> { s.into() }
fn main() {
    let l = Lit::new(vec![1u8, 2, 3]);
    let b: Box<[u32]> = vec![7u32, 8].into();
    let s: Box<str> = String::from("hi").into();
    println!("{:?} {:?} {} {}", l.0, b, s, name(String::from("yo")));
}
