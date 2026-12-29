use std::rc::{self, Rc};
use std::sync::{Arc, Weak};

pub trait ShutdownHandle {
    fn shutdown(&self) -> u32;
}

struct Stream(u32);
impl ShutdownHandle for Stream {
    fn shutdown(&self) -> u32 {
        self.0
    }
}

struct Transport {
    stream: Arc<Stream>,
    local: Rc<Stream>,
}

impl Transport {
    // A call's result cast to an unsized pointer: the call keeps its own type
    // and the cast unsizes the result.
    fn handle(&self) -> Weak<dyn ShutdownHandle> {
        Arc::downgrade(&self.stream) as Weak<dyn ShutdownHandle>
    }
    fn local_handle(&self) -> rc::Weak<dyn ShutdownHandle> {
        Rc::downgrade(&self.local) as rc::Weak<dyn ShutdownHandle>
    }
    fn shared(&self) -> Arc<dyn ShutdownHandle> {
        Arc::clone(&self.stream) as Arc<dyn ShutdownHandle>
    }
}

fn make(n: u32) -> Rc<Stream> {
    Rc::new(Stream(n))
}

fn main() {
    let t = Transport { stream: Arc::new(Stream(5)), local: Rc::new(Stream(6)) };
    let h = t.handle();
    println!("{}", h.upgrade().map(|s| s.shutdown()).unwrap_or(0));
    let l = t.local_handle();
    println!("{}", l.upgrade().map(|s| s.shutdown()).unwrap_or(0));
    let s = t.shared();
    println!("{} {}", s.shutdown(), Arc::strong_count(&t.stream));
    let r = make(7) as Rc<dyn ShutdownHandle>;
    println!("{}", r.shutdown());
    drop(s);
    drop(t);
    println!("{} {}", h.upgrade().is_none(), l.upgrade().is_none());
}
