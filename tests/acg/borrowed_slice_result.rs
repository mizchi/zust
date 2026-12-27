struct Node(u32);
enum Wrap {
    Real(Node),
    Dummy(Node),
}
impl std::ops::Deref for Wrap {
    type Target = Node;
    fn deref(&self) -> &Node {
        match self {
            Self::Real(n) | Self::Dummy(n) => n,
        }
    }
}
fn show(a: &[Node]) {
    println!("{}", a[0].0)
}
fn single<T>(v: &T) -> &[T] {
    std::slice::from_ref(v)
}
fn main() {
    let val = Wrap::Real(Node(46));
    let x = val;
    show(std::slice::from_ref(&x));
    show(single(&x));
    let exact = std::slice::from_ref(&x);
    let _: &[Wrap] = exact;
    let original = Wrap::Dummy(Node(17));
    let reference = &original;
    let y: &[Node] = single(reference);
    show(y);
}
