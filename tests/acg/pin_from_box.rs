use std::pin::Pin;

trait Measure {
    fn measure(&self) -> u32;
}

struct Item(u32);

impl Measure for Item {
    fn measure(&self) -> u32 {
        self.0
    }
}

impl Drop for Item {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn main() {
    let allocated = Box::new(Item(21));
    let address = &*allocated as *const Item;
    let pinned: Pin<Box<Item>> = Pin::from(allocated);
    let reference = pinned.as_ref().get_ref();
    println!("{} {}", reference.measure(), address == reference as *const Item);
    drop(pinned);

    let erased: Box<dyn Measure> = Box::new(Item(24));
    let pinned: Pin<Box<dyn Measure>> = From::from(erased);
    println!("{}", pinned.as_ref().get_ref().measure());
}
