use std::fmt::Display;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

trait Run {
    fn run(self: Pin<&mut Self>) -> u32;
}

struct Counter(u32);

impl Run for Counter {
    fn run(mut self: Pin<&mut Self>) -> u32 {
        self.0 += 1;
        self.0
    }
}

fn main() {
    let n = 2u32;
    let mut m = 3u32;
    let boxed: Pin<Box<u32>> = Box::pin(1);
    let shared: Pin<&u32> = Pin::new(&n);
    let mutable: Pin<&mut u32> = Pin::new(&mut m);
    let rc: Pin<Rc<u32>> = Pin::new(Rc::new(4));
    let arc: Pin<Arc<u32>> = Pin::new(Arc::new(5));
    let boxed: Pin<Box<dyn Display>> = boxed;
    let shared: Pin<&dyn Display> = shared;
    let mutable: Pin<&mut dyn Display> = mutable;
    let rc: Pin<Rc<dyn Display>> = rc;
    let arc: Pin<Arc<dyn Display>> = arc;
    println!("{boxed} {shared} {mutable} {rc} {arc}");
    let shared: Pin<&dyn Display> = mutable;
    println!("{shared}");

    let mut counter = Counter(5);
    let concrete: Pin<&mut Counter> = Pin::new(&mut counter);
    let erased: Pin<&mut dyn Run> = concrete;
    println!("{}", erased.run());

    let bytes = [1u8, 2, 3];
    let array: Pin<&[u8; 3]> = Pin::new(&bytes);
    let slice: Pin<&[u8]> = array;
    println!("{slice:?}");
}
