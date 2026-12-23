#![allow(unreachable_code)]

use std::cell::RefCell;

struct Tag(usize, bool);

impl Drop for Tag {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn main() {
    let numbers = RefCell::new(vec![13usize, 21]);
    let drain = || -> Vec<_> {
        let mut guard = numbers.borrow_mut();
        guard.drain(..).collect()
    };
    let values: Vec<usize> = drain();
    assert_eq!(values, vec![13, 21]);

    {
        let _pair = (&Tag(1, false), Tag(2, Tag(3, true).1));
        println!("ready");
    }

    std::panic::set_hook(Box::new(|_| {}));
    let result = std::panic::catch_unwind(|| {
        let _parts = (
            Tag(4, false),
            &Tag(5, true),
            Tag(6, true),
            &Tag(7, false),
            panic!("last field failed"),
        );
    });
    assert!(result.is_err());
    let result = std::panic::catch_unwind(|| {
        let _parts = [Tag(8, true), Tag(9, Tag(10, false).1), panic!("last element failed")];
    });
    assert!(result.is_err());
}
