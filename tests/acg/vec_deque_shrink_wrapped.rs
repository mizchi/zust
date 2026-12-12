use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;

struct Entry {
    key: u32,
    drops: Rc<Cell<u32>>,
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

fn main() {
    let drops = Rc::new(Cell::new(0));
    let mut queue = VecDeque::with_capacity(8);
    for key in 0..8 {
        queue.push_back(Entry { key, drops: drops.clone() });
    }
    for _ in 0..5 {
        drop(queue.pop_front().unwrap());
    }
    for key in 8..11 {
        queue.push_back(Entry { key, drops: drops.clone() });
    }
    assert!(!queue.as_slices().1.is_empty());
    let before = queue.capacity();
    queue.shrink_to_fit();
    assert!(queue.capacity() >= queue.len() && queue.capacity() < before);
    assert_eq!(drops.get(), 5);
    for key in 5..11 {
        assert_eq!(queue.pop_front().unwrap().key, key);
    }
    queue.shrink_to_fit();
    assert!(queue.make_contiguous().is_empty());
    queue.push_back(Entry { key: 11, drops: drops.clone() });
    assert_eq!(queue.pop_front().unwrap().key, 11);
    assert_eq!(drops.get(), 12);
}
