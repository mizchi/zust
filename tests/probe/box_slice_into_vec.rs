use std::cell::Cell;

struct Owned<'a>(&'a Cell<usize>);

impl Drop for Owned<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

trait OwnIntoVec {
    fn into_vec(self) -> u8;
}

impl OwnIntoVec for Box<[u8]> {
    fn into_vec(self) -> u8 {
        self[0]
    }
}

fn main() {
    let values: Box<[u8]> = Box::new([4, 7]);
    assert_eq!(OwnIntoVec::into_vec(values), 4);

    let drops = Cell::new(0);
    let values: Box<[Owned<'_>]> = Box::new([Owned(&drops), Owned(&drops)]);
    let original = &values[0] as *const Owned<'_>;
    let values = values.into_vec();
    assert!(values.as_ptr() == original);
    assert_eq!(values.len(), 2);
    assert_eq!(drops.get(), 0);
    drop(values);
    assert_eq!(drops.get(), 2);

    let empty: Box<[u16]> = Box::new([]);
    assert!(empty.into_vec().is_empty());
    let zst = <[()]>::into_vec(Box::new([(), (), ()]));
    assert_eq!(zst.len(), 3);
}
