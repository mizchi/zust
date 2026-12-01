// `o.as_mut().map(|v| v.drain(..))` of an `Option<Vec<T>>`: the closure returns the Vec's Drain (regex-syntax's
// `union_into_empty`)
struct Seq {
    literals: Option<Vec<u8>>,
}
fn main() {
    let mut other = Seq { literals: Some(vec![1, 2, 3]) };
    let got: Vec<u8> = {
        let lits2 = other.literals.as_mut().map(|lits| lits.drain(..));
        match lits2 {
            None => vec![],
            Some(d) => d.collect(),
        }
    };
    println!("{:?}", got);
    println!("{:?}", other.literals);
}
