use std::panic::catch_unwind;
use std::sync::{Mutex, RwLock, TryLockError};
fn main() {
    std::panic::set_hook(Box::new(|_| println!("hook")));
    let m = Mutex::new(1);
    let rw = RwLock::new(2);
    assert!(catch_unwind(|| {
        let _read = rw.read().unwrap();
        let _lock = m.lock().unwrap();
        panic!("read");
    }).is_err());
    assert!(matches!(m.try_lock(), Err(TryLockError::Poisoned(_))));
    assert!(rw.try_write().is_ok());
    println!("{} {}", m.is_poisoned(), rw.is_poisoned());
    assert!(catch_unwind(|| {
        let _write = rw.write().unwrap();
        panic!("write");
    }).is_err());
    assert!(matches!(rw.try_read(), Err(TryLockError::Poisoned(_))));
    println!("{}", rw.is_poisoned());
    let mut guard = m.lock().unwrap_err().into_inner();
    assert!(matches!(m.try_lock(), Err(TryLockError::WouldBlock)));
    *guard = 8;
    m.clear_poison();
    drop(guard);
    assert_eq!(*m.lock().unwrap(), 8);
    assert!(rw.read().is_err());
    assert!(rw.try_write().is_err());
    assert!(rw.write().is_err());
    assert_eq!(rw.into_inner().unwrap_err().into_inner(), 2);

    // Acquiring a guard in a destructor during unwind must not poison the lock.
    let clean = Mutex::new(0);
    assert!(catch_unwind(|| {
        let _cleanup = Cleanup(&clean);
        panic!("cleanup");
    }).is_err());
    assert_eq!(*clean.lock().unwrap(), 1);
}

struct Cleanup<'a>(&'a Mutex<i32>);
impl Drop for Cleanup<'_> {
    fn drop(&mut self) {
        *self.0.lock().unwrap() += 1;
    }
}
