// An empty `vec![]` given for a parameter whose bound decides its element: `I: IntoIterator<Item = R>` and
// `B: Into<Vec<u8>>` (regex-syntax's `ClassUnicode::new(vec![])`, `Literal::exact(vec![])`)
#[derive(Debug, Clone, Copy)]
struct R(u32, u32);
#[derive(Debug)]
struct Class { set: Vec<R> }
impl Class {
    fn new<I>(ranges: I) -> Class where I: IntoIterator<Item = R> { Class { set: ranges.into_iter().collect() } }
    fn empty() -> Class { Class::new(vec![]) }
}
#[derive(Debug)]
struct Lit { bytes: Vec<u8> }
impl Lit {
    fn exact<B: Into < Vec < u8 > > >(bytes: B) -> Lit { Lit { bytes: bytes.into() } }
}
fn main() {
    println!("{:?} {:?}", Class::empty(), Class::new(vec![R(1, 2)]));
    println!("{:?} {:?}", Lit::exact(vec![]), Lit::exact("ab"));
}
