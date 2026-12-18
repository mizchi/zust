use std::mem;
use std::pin::Pin;

fn main() {
    let mut values: Pin<Box<[u8]>> = Box::pin([1, 2]);
    let previous = mem::replace(&mut values, Box::pin([]));
    assert_eq!(previous.as_ref().get_ref(), &[1, 2]);
    assert!(values.as_ref().get_ref().is_empty());
}
