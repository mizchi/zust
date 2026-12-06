use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, Ordering};

struct Packet<T> {
    on_stack: bool,
    ready: AtomicBool,
    msg: UnsafeCell<Option<T>>,
}

impl<T> Packet<T> {
    fn message_on_stack(msg: T) -> Packet<T> {
        Packet { on_stack: true, ready: AtomicBool::new(true), msg: UnsafeCell::new(Some(msg)) }
    }
    fn wait_ready(&self) {
        assert!(self.on_stack);
        assert!(self.ready.load(Ordering::Acquire));
    }
}

enum Selection {
    Timeout,
    Received,
}

struct Timeout;

struct Context;

impl Context {
    fn with<F: FnOnce(&Context) -> R, R>(f: F) -> R {
        f(&Context)
    }
}

fn receive<T>(msg: T, selection: Selection) -> Result<T, Timeout> {
    Context::with(|_cx| {
        let mut packet = Packet::<T>::message_on_stack(msg);
        let _ = &mut packet as *mut Packet<T> as *mut ();
        match selection {
            Selection::Timeout => Err(Timeout),
            Selection::Received => {
                packet.wait_ready();
                unsafe { Ok(packet.msg.get().replace(None).unwrap()) }
            }
        }
    })
}

fn main() {
    let mut scalar = 1u32;
    let pointer = &raw mut scalar;
    let old = unsafe {
        pointer.replace({
            pointer.write(2);
            3
        })
    };
    println!("{old} {scalar}");
    assert!(receive(String::new(), Selection::Timeout).is_err());
    match receive(String::from("received"), Selection::Received) {
        Ok(x) => println!("{x}"),
        Err(_) => println!("timeout"),
    }
}
