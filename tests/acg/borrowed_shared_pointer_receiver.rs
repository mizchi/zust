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
}
