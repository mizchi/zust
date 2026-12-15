trait Make: Sized {
    fn make(&self) -> Self;
}

struct Value(u8);

impl Make for Value {
    fn make(&self) -> Self {
        Value(self.0 + 1)
    }
}

fn main() {
    let value: Value = Make::make(&Box::new(Value(6)));
    assert_eq!(value.0, 7);
}
