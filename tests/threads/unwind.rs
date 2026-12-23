use std::panic::{catch_unwind, resume_unwind};
use std::sync::mpsc::{channel, Sender};
use std::thread;

struct Notify(Sender<&'static str>, &'static str);
impl Drop for Notify {
    fn drop(&mut self) {
        self.0.send(self.1).unwrap();
    }
}

struct Outer(Notify);
impl Drop for Outer {
    fn drop(&mut self) {
        panic!("in destructor");
    }
}

fn main() {
    std::panic::set_hook(Box::new(|_| println!("hook")));
    let (tx, rx) = channel();
    let captured = Notify(tx.clone(), "capture");
    let handle = thread::spawn(move || {
        let _capture = captured;
        let payload = catch_unwind(move || {
            let _outer = Outer(Notify(tx, "field"));
        }).unwrap_err();
        resume_unwind(payload);
    });
    let err = handle.join().unwrap_err();
    println!("joined {}", *err.downcast_ref::<&'static str>().unwrap());
    println!("{}", rx.recv().unwrap());
    println!("{}", rx.recv().unwrap());
    assert!(rx.recv().is_err());
}
