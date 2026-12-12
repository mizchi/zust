use std::collections::BTreeSet;

#[derive(Clone, Copy)]
enum Value {
    Known,
    Unknown(u16),
}

impl From<Value> for u16 {
    fn from(element: Value) -> Self {
        match element {
            Value::Known => 1,
            Value::Unknown(number) => number,
        }
    }
}

fn duplicates<I: IntoIterator<Item = E>, E: Into<T>, T: Eq + Ord>(iter: I) -> bool {
    let mut seen: BTreeSet<T> = BTreeSet::new();
    for element in iter {
        if !seen.insert(element.into()) {
            return true;
        }
    }
    false
}

fn main() {
    let values = vec![Value::Known, Value::Unknown(2), Value::Unknown(1)];
    assert!(duplicates::<_, _, u16>(values.iter().cloned()));
}
