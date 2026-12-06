use std::sync::Mutex;

fn main() {
    let mutex = Mutex::new(vec![1u8, 2, 3, 4]);
    let drained: Vec<_> = mutex.lock().unwrap().drain(..2).map(|value| {
        assert!(mutex.try_lock().is_err());
        value
    }).collect();
    let drained_again: Vec<_> = (*mutex.lock().unwrap()).drain(1..=1).map(|value| {
        assert!(mutex.try_lock().is_err());
        value
    }).collect();
    println!("{drained:?} {drained_again:?} {:?}", mutex.lock().unwrap().as_slice());
}
