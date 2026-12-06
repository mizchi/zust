struct Slot<T>(*const T);

impl<T> Slot<T> {
    fn empty() -> Self {
        Slot(std::ptr::null())
    }
}

struct Holder<T> {
    slots: Box<[Slot<T>]>,
}

impl<T> Holder<T> {
    fn new() -> Self {
        let mut slots = Vec::with_capacity(2);
        for _ in 0..2 {
            slots.push(Slot::empty());
        }
        Self { slots: slots.into() }
    }
}

fn main() {
    let holder = Holder::<u32>::new();
    println!("{} {}", holder.slots.len(), holder.slots[0].0.is_null());
}
