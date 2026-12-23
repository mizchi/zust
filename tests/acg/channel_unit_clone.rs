use std::sync::mpsc::{Receiver, channel};

fn deliver<T: Clone>(value: T) -> Receiver<T> {
    let (tx, rx) = channel();
    tx.send(value.clone()).unwrap();
    rx
}

fn main() {
    println!("{:?} {}", deliver(()).recv().unwrap(), deliver(12u16).recv().unwrap());
}
