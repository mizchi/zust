// A `Copy` field taken by value as a method's receiver through an overloaded deref (`self.mutex.expect(..)` with
// `self: Pin<&mut Self>`, futures-util's MutexLockFuture::poll): the copy holds what the field holds, not the borrow
// the deref takes of `self`, which may then be written
use std::cell::Cell;
use std::pin::Pin;

struct Mutex<T: ?Sized> {
    state: Cell<usize>,
    value: T,
}

impl<T: ?Sized> Mutex<T> {
    fn try_lock(&self) -> Option<&T> {
        if self.state.get() > 0 { Some(&self.value) } else { None }
    }
    fn remove_waker(&self, key: usize) {
        self.state.set(key);
    }
}

struct LockFuture<'a, T: ?Sized> {
    mutex: Option<&'a Mutex<T>>,
    wait_key: usize,
}

impl<'a, T: ?Sized> LockFuture<'a, T> {
    fn poll(mut self: Pin<&mut Self>) -> Option<&'a T> {
        let mutex = self.mutex.expect("polled after completion");
        if let Some(lock) = mutex.try_lock() {
            mutex.remove_waker(self.wait_key);
            self.mutex = None;
            return Some(lock);
        }
        self.wait_key += 1;
        None
    }
}

struct Guard<'a> {
    slot: Option<&'a str>,
    hits: u32,
}

impl Guard<'_> {
    fn touch(self: Pin<&mut Self>) -> usize {
        let s = self.slot.unwrap_or("none");
        let this = self.get_mut();
        this.hits += 1;
        this.slot = None;
        s.len()
    }
}

fn main() {
    let m = Mutex { state: Cell::new(1), value: 5u8 };
    let mut f = LockFuture { mutex: Some(&m), wait_key: 3 };
    println!("{:?} {} {}", Pin::new(&mut f).poll(), f.mutex.is_none(), m.state.get());
    let idle = Mutex { state: Cell::new(0), value: 1u8 };
    let mut g = LockFuture { mutex: Some(&idle), wait_key: 0 };
    println!("{:?} {}", Pin::new(&mut g).poll(), g.wait_key);
    let mut h = Guard { slot: Some("abc"), hits: 0 };
    println!("{} {} {:?}", Pin::new(&mut h).touch(), h.hits, h.slot);
}
