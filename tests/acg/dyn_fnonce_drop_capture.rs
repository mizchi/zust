// `Box<dyn FnOnce(..)>` of a closure that gives away a capture whose type has a Drop impl: the call takes the closure
// (the entry that owns its environment), frees the box and leaves it empty; one never called is dropped by the box.
struct Fd(i32);
impl Drop for Fd {
    fn drop(&mut self) {
        println!("drop Fd({})", self.0);
    }
}
fn show(f: &Fd) -> i32 {
    f.0
}
struct Job {
    run: Option<Box<dyn FnOnce() -> Fd + Send>>,
}
fn main() {
    let s = String::from("text");
    let b: Box<dyn FnOnce() -> String> = Box::new(move || s);
    println!("{}", b());
    let v = vec![1, 2];
    let b: Box<dyn FnOnce() -> usize> = Box::new(move || { let w = v; w.len() });
    drop(b);
    let f = Fd(1);
    let g = Fd(2);
    let b: Box<dyn FnOnce(u8) -> Fd> = Box::new(move |n| { println!("n={n} g={}", show(&g)); f });
    let back = b(7);
    println!("back {}", back.0);
    let f = Fd(3);
    let b: Box<dyn FnOnce() -> Fd + Send> = Box::new(move || f);
    drop(b);
    // in a field, taken and called; one left in place is dropped with its owner
    let f = Fd(4);
    let mut job = Job { run: Some(Box::new(move || f)) };
    let got = (job.run.take().unwrap())();
    println!("got {} {}", got.0, job.run.is_none());
    drop(got);
    let f = Fd(5);
    let job = Job { run: Some(Box::new(move || f)) };
    drop(job);
    // jobs in a queue, as a thread pool's
    let mut queue: Vec<Box<dyn FnOnce() -> i32>> = Vec::new();
    for k in 0..3 {
        let f = Fd(10 + k);
        queue.push(Box::new(move || { let own = f; own.0 * 2 }));
    }
    let last = queue.pop().unwrap();
    for job in queue {
        println!("ran {}", job());
    }
    drop(last);
    // one that captures nothing, and a fn item
    let b: Box<dyn FnOnce(i32) -> i32> = Box::new(|x| x + 1);
    println!("{}", b(1));
    fn twice(x: i32) -> i32 { x * 2 }
    let b: Box<dyn FnOnce(i32) -> i32> = Box::new(twice);
    println!("{}", b(4));
    println!("end");
}
