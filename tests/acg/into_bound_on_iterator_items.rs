use std::collections::BTreeSet;

struct Value(u16);

impl From<Value> for u16 {
    fn from(value: Value) -> Self { value.0 }
}

impl From<Value> for u32 {
    fn from(value: Value) -> Self { u32::from(value.0 % 2) }
}

fn distinct<I, J, A, B, X, Y>(left: I, right: J) -> (usize, usize)
where
    I: IntoIterator<Item = A>,
    J: IntoIterator<Item = B>,
    A: Into<X>,
    B: Into<Y>,
    X: Ord,
    Y: Ord,
{
    let mut left_seen = BTreeSet::new();
    let mut right_seen = BTreeSet::new();
    for item in left {
        left_seen.insert(item.into());
    }
    for item in right {
        right_seen.insert(item.into());
    }
    (left_seen.len(), right_seen.len())
}

fn main() {
    let sizes = distinct::<_, _, _, _, u16, u32>([Value(1), Value(3)], [Value(1), Value(3)]);
    assert_eq!(sizes, (2, 1));
}
