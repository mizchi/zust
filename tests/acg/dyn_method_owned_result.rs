use std::sync::Arc;

trait Item {
    fn value(&self) -> u8;
}

impl Item for u8 {
    fn value(&self) -> u8 { *self }
}

trait Factory {
    fn make(&self, value: u8) -> Option<Box<dyn Item>>;
}

impl Factory for () {
    fn make(&self, value: u8) -> Option<Box<dyn Item>> {
        Some(Box::new(value))
    }
}

struct Owner {
    factory: Box<dyn Factory>,
}

fn select() -> Option<(Arc<Owner>, Box<dyn Item>)> {
    let owner = Arc::new(Owner { factory: Box::new(()) });
    if let Some(item) = owner.factory.make(11) {
        return Some((owner, item));
    }
    None
}

fn main() {
    let (owner, item) = select().unwrap();
    assert_eq!(owner.factory.make(13).unwrap().value(), 13);
    drop(owner);
    assert_eq!(item.value(), 11);
}
