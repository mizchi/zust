use std::{any::Any, panic, thread};

fn run() -> thread::Result<u8> {
    panic::catch_unwind(|| 9u8)
}

fn caller_error() -> thread::Result<u8> {
    Err(Box::new(4u8))
}

fn main() {
    let joined: Result<u8, Box<dyn Any + Send>> = thread::spawn(|| 7u8).join();
    println!("{} {}", joined.unwrap(), run().unwrap());
    let error = caller_error().unwrap_err();
    println!("{:?} {}", error, error.downcast_ref::<u8>().unwrap());
}
