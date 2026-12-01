// A slice's methods through a `&Box<[u8]>`, a `ref` binding of a boxed slice (regex-syntax's
// `HirKind::Literal(Literal(ref bytes)) => bytes.to_vec()` / `literal.len()`)
struct Literal(Box<[u8]>);
enum Kind { Lit(Literal), Empty }
fn bytes_of(k: &Kind) -> Option<Vec<u8>> {
    let literal = match *k {
        Kind::Lit(Literal(ref bytes)) => bytes,
        Kind::Empty => return None,
    };
    if literal.len() != 2 {
        return None;
    }
    Some(literal.to_vec())
}
fn main() {
    let k = Kind::Lit(Literal(vec![1u8, 2].into_boxed_slice()));
    let b: Box<[u32]> = vec![5, 6, 7].into_boxed_slice();
    let r = &b;
    println!("{:?} {:?} {} {:?} {:?}", bytes_of(&k), bytes_of(&Kind::Empty), r.len(), r.to_vec(), r.iter().max());
}
