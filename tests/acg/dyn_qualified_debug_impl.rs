mod message {
    use std::fmt;
    pub trait Value { fn value(&self) -> u32; }
    impl Value for u32 { fn value(&self) -> u32 { *self } }
    impl fmt::Debug for dyn Value {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "value={}", self.value()) }
    }
    impl fmt::Display for dyn Value {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Debug::fmt(self, f) }
    }
}
fn main() {
    let value: &dyn message::Value = &29u32;
    println!("{}", value);
}
