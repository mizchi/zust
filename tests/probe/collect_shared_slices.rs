use std::rc::Rc;
use std::sync::Arc as Shared;

struct Entry<'a>(&'a std::cell::Cell<usize>, u16);

impl Drop for Entry<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

fn main() {
    let numbers: Rc<[u8]> = (1..4).collect();
    assert_eq!(&*numbers, &[1, 2, 3]);
    let numbers = (3..6).collect::<Shared < [u16] >>();
    assert_eq!(&*numbers, &[3, 4, 5]);
    let inferred: Rc<[_]> = [13u16, 21].into_iter().collect();
    assert_eq!(&*inferred, &[13u16, 21]);
    let empty: Shared<[u64]> = std::iter::empty().collect();
    assert!(empty.is_empty());
    let zsts: Rc<[()]> = (0..5).map(|_| ()).collect();
    assert_eq!(zsts.len(), 5);

    let dropped = std::cell::Cell::new(0);
    let local: Rc<[Entry<'_>]> = (0..3).map(|n| Entry(&dropped, n)).collect();
    let atomic: Shared<[Entry<'_>]> = (3..5).map(|n| Entry(&dropped, n)).collect();
    assert_eq!(local[1].1, 1);
    assert_eq!(atomic[1].1, 4);
    let copy = local.clone();
    let shared = atomic.clone();
    drop(local);
    drop(atomic);
    assert_eq!(dropped.get(), 0);
    drop(copy);
    assert_eq!(dropped.get(), 3);
    drop(shared);
    assert_eq!(dropped.get(), 5);
}
