use std::any::Any;
use std::rc::Rc;

#[repr(align(64))]
struct Payload(u32);

impl Drop for Payload {
    fn drop(&mut self) {
        println!("dropped {}", self.0);
    }
}

fn recover<T: 'static>(data: Rc<dyn Any>) -> Rc<T> {
    data.downcast::<T>().unwrap()
}

fn main() {
    let value = Rc::new(Payload(42));
    let weak = Rc::downgrade(&value);
    let erased: Rc<dyn Any> = value.clone();
    let erased = erased.downcast::<String>().err().unwrap();
    println!("{}", Rc::strong_count(&erased));
    let restored = recover::<Payload>(erased);
    println!("{} {}", Rc::ptr_eq(&value, &restored), restored.0);
    drop(value);
    println!("{} {}", Rc::strong_count(&restored), Rc::weak_count(&restored));
    drop(restored);
    println!("{}", weak.upgrade().is_none());
}
