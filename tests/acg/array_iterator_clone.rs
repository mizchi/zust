use std::cell::Cell;

struct Item<'a> {
    id: u8,
    drops: &'a Cell<usize>,
}

impl Clone for Item<'_> {
    fn clone(&self) -> Self {
        Self { id: self.id, drops: self.drops }
    }
}

impl Drop for Item<'_> {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

fn copy_remaining<I: Clone>(iter: &I) -> I {
    iter.clone()
}

fn main() {
    let drops = Cell::new(0);
    let mut source = [
        Item { id: 1, drops: &drops },
        Item { id: 2, drops: &drops },
        Item { id: 3, drops: &drops },
        Item { id: 4, drops: &drops },
    ].into_iter();
    println!("{} {}", source.next().unwrap().id, source.next_back().unwrap().id);
    let mut copy = copy_remaining(&source);
    println!("{} {}", source.next().unwrap().id, copy.next_back().unwrap().id);
    drop(copy);
    drop(source);
    println!("{}", drops.get());
}
