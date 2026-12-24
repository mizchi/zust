use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread;

fn main() {
    std::panic::set_hook(Box::new(|_| println!("hook")));
    let pair = Arc::new((Mutex::new(false), Condvar::new()));
    let child = pair.clone();
    let ready = pair.0.lock().unwrap();
    let handle = thread::spawn(move || {
        let mut flag = child.0.lock().unwrap();
        *flag = true;
        child.1.notify_one();
        panic!("worker");
    });
    let guard = pair.1.wait_while(ready, |flag| !*flag).unwrap_err().into_inner();
    assert!(*guard);
    drop(guard);
    let err = handle.join().unwrap_err();
    println!("joined {}", *err.downcast_ref::<&'static str>().unwrap());
    assert!(pair.0.is_poisoned());

    let mut lock = RwLock::new(7);
    assert!(std::panic::catch_unwind(|| {
        let _writer = lock.write().unwrap();
        panic!("writer");
    }).is_err());
    assert_eq!(*lock.get_mut().unwrap_err().into_inner(), 7);
    lock.clear_poison();
    assert_eq!(*lock.read().unwrap(), 7);
}
