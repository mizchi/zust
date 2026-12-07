use std::borrow::Borrow;
use std::rc::Rc;
use std::sync::Arc;

struct Source<T>(T);

impl<T> Source<T> {
    fn get(&self) -> &T {
        &self.0
    }
}

struct Holder<T, B: Borrow<Source<T>>> {
    item: B,
    marker: std::marker::PhantomData<T>,
}

impl<T, B: Borrow<Source<T>>> Holder<T, B> {
    fn get(&self) -> &T {
        self.item.borrow().get()
    }
}

fn main() {
    let arc = Holder::<u8, _> { item: Arc::new(Source(7u8)), marker: std::marker::PhantomData };
    let rc = Rc::new(Source(11u8));
    let borrowed: &Source<u8> = rc.borrow();
    println!("{} {}", arc.get(), borrowed.get());
}
