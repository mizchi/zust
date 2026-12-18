use std::ops::{Deref, DerefMut};
use std::{rc::Rc, sync::Arc};

struct Counter<T> {
    value: T,
}

impl<T> Counter<T> {
    fn arc_value(self: &Arc<Self>) -> &T {
        &self.value
    }

    fn arc_count(self: &Arc<Self>) -> usize {
        Arc::strong_count(self)
    }

    fn rc_count(self: &Rc<Self>) -> usize {
        Rc::strong_count(self)
    }

    fn through_arc(self: &Arc<Self>) -> (&T, usize) {
        (self.arc_value(), self.arc_count())
    }
}

trait WrapperCount {
    fn arc_count(&self) -> usize;
}

impl WrapperCount for Arc<Counter<u32>> {
    fn arc_count(&self) -> usize {
        0
    }
}

fn through_mut(counter: &mut Arc<Counter<u32>>) -> &u32 {
    counter.arc_value()
}

struct Payload<T>(T);

impl<T> Payload<T> {
    fn boxed_value(self: &Box<Self>) -> &T {
        &self.0
    }
}

trait BoxValue {
    fn boxed_value(&self) -> &u32;
}

impl BoxValue for Box<Payload<u32>> {
    fn boxed_value(&self) -> &u32 {
        &0
    }
}

trait ReplaceBox {
    fn replace_box(self: &mut Box<Self>, value: usize);
}

struct Tracked(usize);

impl ReplaceBox for Tracked {
    fn replace_box(self: &mut Box<Self>, value: usize) {
        *self = Box::new(Tracked(value));
    }
}

impl Drop for Tracked {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn replace_borrowed(boxed: &mut Box<Tracked>) {
    boxed.replace_box(12);
}

struct Wrapper {
    left: Box<Tracked>,
    right: Box<Tracked>,
}

impl Deref for Wrapper {
    type Target = Box<Tracked>;

    fn deref(&self) -> &Self::Target {
        &self.left
    }
}

impl DerefMut for Wrapper {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.right
    }
}

fn main() {
    let mut arc = Arc::new(Counter { value: 7u32 });
    let second = Arc::clone(&arc);
    let (value, count) = arc.through_arc();
    println!("{value} {count}");
    println!("{}", through_mut(&mut arc));
    drop(second);
    println!("{}", arc.arc_count());
    println!("{}", WrapperCount::arc_count(&arc));

    let rc = Rc::new(Counter { value: 3u32 });
    let second = Rc::clone(&rc);
    println!("{}", rc.rc_count());
    drop(second);
    println!("{}", (&rc).rc_count());

    let payload = Box::new(Payload(21u32));
    println!("{}", payload.boxed_value());
    println!("{}", BoxValue::boxed_value(&payload));
    let borrowed = &&payload;
    println!("{}", borrowed.boxed_value());
    println!("{}", Box::new(Payload(22u32)).boxed_value());

    let mut boxed = Box::new(Tracked(10));
    boxed.replace_box(11);
    replace_borrowed(&mut boxed);
    println!("{}", boxed.0);
    drop(boxed);
    Box::new(Tracked(13)).replace_box(14);

    let mut wrapper = Wrapper {
        left: Box::new(Tracked(15)),
        right: Box::new(Tracked(16)),
    };
    wrapper.replace_box(17);
    println!("{} {}", wrapper.left.0, wrapper.right.0);
}
