use std::cell::UnsafeCell;
use std::task::Waker;

fn main() {
    let slot = UnsafeCell::new(None::<Waker>);
    unsafe {
        *slot.get() = Waker::noop().clone().into();
    }
    let value = Option::from(String::from("payload"));
    println!("{} {value:?}", slot.into_inner().is_some());
}
