// A let's initializer whose value holds a `Box<dyn Trait>` with no lifetime: its guards, a MutexGuard or a RefCell's
// borrow, are dropped at the end of the let, as rustc drops them, and not kept to the end of the block. A pop of a
// queue of boxed closures under a lock, a thread pool's `Box<dyn FnOnce() + Send>` jobs and a RefCell of boxed
// values. A `Box<dyn Fn() + 'a>` that borrows an argument keeps the borrow
use std::cell::RefCell;
use std::fmt::{Debug, Display};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;

struct Tasks {
    q: Mutex<Vec<Box<dyn Fn(&Tasks) -> u32 + Send>>>,
}

struct Queue<'a> {
    q: Mutex<Vec<Box<dyn Fn() -> u32 + Send + 'a>>>,
}

fn drain(t: &Queue<'_>) -> u32 {
    let mut sum = 0;
    loop {
        let next = t.q.lock().unwrap().pop();
        let free = t.q.try_lock().is_ok();
        match next {
            Some(f) => sum += f() + free as u32,
            None => break,
        }
    }
    sum
}

fn counter<'a>(s: &'a String) -> Box<dyn Fn() -> usize + 'a> {
    Box::new(move || s.len())
}

type Job = Box<dyn FnOnce() -> usize + Send>;

fn main() {
    // (a task that pushes another task: the queue's lock is free while each one runs)
    let t = Tasks { q: Mutex::new(Vec::new()) };
    t.q.lock().unwrap().push(Box::new(|t: &Tasks| {
        t.q.lock().unwrap().push(Box::new(|_: &Tasks| 2));
        1
    }));
    let mut sum = 0;
    loop {
        let next = t.q.lock().unwrap().pop();
        match next {
            Some(f) => sum += f(&t),
            None => break,
        }
    }
    println!("{}", sum);

    let c: RefCell<Vec<Box<dyn Debug>>> = RefCell::new(vec![Box::new(1), Box::new("two")]);
    let last = c.borrow_mut().pop();
    c.borrow_mut().push(Box::new(3.5));
    let first = c.borrow().first().map(|b| format!("{:?}", b));
    c.borrow_mut().clear();
    println!("{:?} {:?} {}", last, first, c.borrow().len());

    let m: Mutex<Vec<(u8, Box<dyn Display + Send>)>> = Mutex::new(vec![(1, Box::new("a")), (2, Box::new(5))]);
    let top = m.lock().unwrap().pop();
    let free = m.try_lock().is_ok();
    let n = m.lock().unwrap().len();
    if let Some((k, v)) = top {
        println!("{} {} {} {}", k, v, free, n);
    }

    let k = 5;
    let q = Queue { q: Mutex::new(Vec::new()) };
    q.q.lock().unwrap().push(Box::new(|| k));
    q.q.lock().unwrap().push(Box::new(|| 1));
    println!("{}", drain(&q));

    // (workers that take a job under the receiver's lock and run it with the lock free)
    let (tx, rx) = mpsc::channel::<Job>();
    let rx = Arc::new(Mutex::new(rx));
    let (done_tx, done_rx) = mpsc::channel();
    let workers: Vec<_> = (0..3)
        .map(|_| {
            let rx = Arc::clone(&rx);
            let done_tx = done_tx.clone();
            thread::spawn(move || loop {
                let job = rx.lock().unwrap().recv();
                match job {
                    Ok(job) => done_tx.send(job()).unwrap(),
                    Err(_) => break,
                }
            })
        })
        .collect();
    for i in 0..6 {
        tx.send(Box::new(move || i * 10)).unwrap();
    }
    drop(tx);
    let mut got: Vec<usize> = (0..6).map(|_| done_rx.recv().unwrap()).collect();
    got.sort();
    for w in workers {
        w.join().unwrap();
    }
    println!("{:?}", got);

    let s = String::from("xyz");
    let g = counter(&s);
    println!("{}", g());
    drop(g);
    drop(s);
}
