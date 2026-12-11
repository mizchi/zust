trait Value {
    fn get(&self) -> u32;
}

struct Number(u32);
impl Value for Number {
    fn get(&self) -> u32 {
        self.0
    }
}

impl Clone for Box<dyn Value> {
    fn clone(&self) -> Self {
        Box::new(Number(self.get() + 1))
    }
}

fn main() {
    let first: Box<dyn Value> = Box::new(Number(41));
    let values = vec![first];
    let cloned = values.clone();
    assert_eq!(values[0].get(), 41);
    assert_eq!(cloned[0].get(), 42);
}
