use std::io::{self, Write};
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;
fn main() {
    let out = io::stdout().lock();
    let mut guard = io::stderr().lock();
    let (tx, rx) = channel::<()>();
    let other = thread::spawn(move || {
        tx.send(()).unwrap();
        let mut stderr = io::stderr();
        stderr.write_all(b"thread write\n").unwrap();
        eprintln!("thread macro");
    });
    rx.recv().unwrap();
    thread::sleep(Duration::from_millis(25));
    guard.write_all(b"guard write\n").unwrap();
    eprintln!("guard macro");
    drop(guard);
    other.join().unwrap();
    drop(out);
}
