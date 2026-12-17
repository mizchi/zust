use std::cell::Cell;
use std::rc::Rc;

struct CountDrops<'a>(&'a Cell<u32>);

impl Drop for CountDrops<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

fn main() {
    let drops = Cell::new(0);
    let owner = Rc::new(CountDrops(&drops));
    let weak = Rc::downgrade(&owner);
    let raw = Rc::into_raw(owner.clone());
    assert_eq!(Rc::strong_count(&owner), 2);
    assert_eq!(raw, Rc::as_ptr(&owner));
    drop(owner);
    assert_eq!(drops.get(), 0);

    let recovered = unsafe { Rc::from_raw(raw) };
    assert_eq!(Rc::strong_count(&recovered), 1);
    drop(recovered);
    assert_eq!(drops.get(), 1);
    assert!(weak.upgrade().is_none());

    let array: Rc<[u32; 3]> = Rc::new([17, 29, 37]);
    let slice: Rc<[u32]> = array;
    let raw = Rc::into_raw(slice);
    let recovered = unsafe { Rc::from_raw(raw) };
    assert_eq!(recovered.len(), 3);
    assert_eq!(recovered[2], 37);
}
