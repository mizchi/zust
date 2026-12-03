use std::cmp::Ordering;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Key(Box<[i16]>);

fn main() {
    let empty = Key(Vec::new().into_boxed_slice());
    let a = Key(vec![-2, 5].into_boxed_slice());
    let b = Key(vec![-2, 5, 1].into_boxed_slice());
    let c = Key(vec![-1].into_boxed_slice());
    assert!(empty < a);
    assert!(a < b);
    assert!(b < c);
    assert!(matches!(b.cmp(&a), Ordering::Greater));
    assert!(matches!(a.cmp(&a), Ordering::Equal));
    assert!(matches!(c.partial_cmp(&c), Some(Ordering::Equal)));

    let x: Box<[f32]> = vec![f32::NAN].into_boxed_slice();
    let y: Box<[f32]> = vec![1.0].into_boxed_slice();
    assert!(!(x < y));
    assert!(!(x >= y));

    let a = String::from("aé").into_boxed_str();
    let b = String::from("aê").into_boxed_str();
    assert!(a < b);
}
