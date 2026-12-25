struct Trace(i32);

impl Drop for Trace {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn queued(f: impl FnOnce() + 'static) -> Box<dyn FnOnce()> {
    Box::new(f)
}

fn main() {
    let a = Trace(1);
    let run: Box<dyn FnOnce()> = Box::new(move || drop(a));
    queued(run)();

    let b = Trace(2);
    let cancel: Box<dyn FnOnce()> = Box::new(move || drop(b));
    drop(queued(cancel));

    let c = Trace(3);
    let once: Box<dyn FnOnce(i32) -> i32> = Box::new(move |n| {
        drop(c);
        n + 1
    });
    let forward: Box<dyn FnOnce(i32) -> i32> = Box::new(once);
    println!("{}", forward(4));

    let mut total = 10;
    let add: Box<dyn FnMut(i32) -> i32> = Box::new(move |n| {
        total += n;
        total
    });
    let mut twice: Box<dyn FnMut(i32) -> i32> = Box::new(add);
    println!("{}", twice(7));
    println!("{}", twice(8));

    let sum: Box<dyn Fn(i32, i32) -> i32> = Box::new(|x, y| x + y);
    let sum2: Box<dyn Fn(i32, i32) -> i32> = Box::new(sum);
    println!("{}", sum2(5, 6));
}
