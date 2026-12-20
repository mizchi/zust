// std::thread::scope: threads that borrow what outlives the scope, joined by their handles or by the scope's end, a
// thread spawned by a scoped thread, and the results a handle joins
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread::{self, Scope, ScopedJoinHandle};

fn summer<'scope, 'env>(s: &'scope Scope<'scope, 'env>, xs: &'env [u32]) -> ScopedJoinHandle<'scope, u32> {
    s.spawn(move || xs.iter().sum())
}

fn main() {
    let data = vec![1, 2, 3, 4, 5, 6];
    let total = thread::scope(|s| s.spawn(|| data.iter().sum::<i32>()).join().unwrap());
    let mut parts = vec![0; 3];
    thread::scope(|s| {
        for (slot, chunk) in parts.iter_mut().zip(data.chunks(2)) {
            s.spawn(move || *slot = chunk.iter().product());
        }
    });
    let squares: Vec<i32> = thread::scope(|s| {
        let handles: Vec<_> = (0..4).map(|i| s.spawn(move || i * i)).collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    println!("{} {:?} {:?}", total, parts, squares);

    let mut v = vec![10, 20, 30, 40];
    let (a, b) = v.split_at_mut(2);
    thread::scope(|s| {
        s.spawn(|| a[0] += 1);
        s.spawn(|| b[1] += 2);
    });
    let mut n = 0;
    thread::scope(|s| {
        s.spawn(|| n += 5);
    });
    v.push(n);
    println!("{:?}", v);

    let hits = AtomicUsize::new(0);
    let xs = [1u32, 2, 3];
    let got = thread::scope(|s| {
        let h = summer(s, &xs);
        s.spawn(|| {
            s.spawn(|| hits.fetch_add(1, Ordering::SeqCst));
            hits.fetch_add(10, Ordering::SeqCst);
        });
        let finished = loop {
            if h.is_finished() {
                break true;
            }
            thread::yield_now();
        };
        (finished, h.join().unwrap())
    });
    println!("{:?} {}", got, hits.load(Ordering::SeqCst));

    let m = Mutex::new(Vec::new());
    thread::scope(|s| {
        for i in 0..4 {
            let m = &m;
            s.spawn(move || m.lock().unwrap().push(i));
        }
    });
    let mut pushed = m.into_inner().unwrap();
    pushed.sort();
    println!("{:?}", pushed);
}
