struct Value(i64);

impl From<i64> for Value {
    fn from(integer: i64) -> Self {
        Self(integer)
    }
}

fn convert<V: Into<Value>>(value: V) -> Value {
    value.into()
}

struct Values(Vec<Value>);

impl Values {
    fn push<V: Into<Value>>(&mut self, value: V) {
        self.0.push(value.into());
    }
}

fn main() {
    let mut values = Values(Vec::new());
    values.push(7);
    let sum = values.0[0].0 + convert(-3).0;
    assert_eq!(sum, 4);
    println!("{sum}");
}
