use std::{cell::Cell, pin::{Pin, pin}};

struct Item<'a>(&'a Cell<u8>, u8);

impl Drop for Item<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

fn value(pinned: Pin<&mut Item<'_>>) -> u8 {
    pinned.1
}

fn identity<T>(value: T) -> T {
    value
}

fn main() {
    let drops = Cell::new(0);
    {
        let item = Item(&drops, 3);
        let mut pinned = pin!(item,);
        pinned.as_mut().get_mut().1 = 5;
        println!("{} {}", pinned.1, drops.get());
        println!("{} {}", value(core::pin::pin!(Item(&drops, 8))), drops.get());
        println!("{}", drops.get());
    }
    println!("{}", drops.get());
    {
        use ::core::pin::pin as hold;
        let x = hold!(7);
        println!("{}", *x);
    }
    println!("{}", stringify!(core::pin::pin!(9)));
    let empty = identity(&mut { [0u8; 0] });
    assert_eq!(empty.len(), 0);
}
