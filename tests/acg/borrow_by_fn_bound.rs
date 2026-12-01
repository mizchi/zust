// `p.borrow()` of a `P: Borrow<Properties>` given the Properties themselves or references to them (regex-syntax's
// `Properties::union`): std's `impl<T> Borrow<T> for T` and `impl Borrow<T> for &T`
use std::borrow::Borrow;
#[derive(Clone, Copy, Debug)]
struct Properties { len: Option<usize>, n: usize }
impl Properties {
    fn static_len(&self) -> Option<usize> { self.len }
    fn union<I, P>(props: I) -> Properties
    where
        I: IntoIterator<Item = P>,
        P: Borrow<Properties>,
    {
        let mut it = props.into_iter().peekable();
        let first = it.peek().and_then(|p| p.borrow().static_len());
        let mut n = 0;
        for p in it {
            n += p.borrow().n;
        }
        Properties { len: first, n }
    }
}
fn main() {
    let a = Properties { len: Some(3), n: 1 };
    let b = Properties { len: None, n: 2 };
    println!("{:?}", Properties::union(vec![a, b]));
    println!("{:?}", Properties::union(vec![&b, &a]));
}
