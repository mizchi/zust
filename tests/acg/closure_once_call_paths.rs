// An FnOnce closure that gives away a Drop capture, called by value from other places than the function that made
// it: another closure's body (which holds it as a capture), a closure's parameter, a field, an opaque result, a
// boxed FnOnce, a thread. Each call takes the entry that owns the environment.
struct Fd(i32);
impl Drop for Fd {
    fn drop(&mut self) {
        println!("drop Fd({})", self.0);
    }
}
struct Holder<F: FnOnce() -> Fd> {
    f: F,
}
impl<F: FnOnce() -> Fd> Holder<F> {
    fn run(self) -> Fd {
        (self.f)()
    }
}
fn make(n: i32) -> impl FnOnce() -> Fd {
    let f: Fd = Fd(n);
    move || f
}
fn apply<F: FnOnce() -> Fd>(f: F) -> Fd {
    f()
}
fn deep() {
    // three levels: the innermost body calls a closure made two bodies out
    let f = Fd(11);
    let g = move || f;
    let h = move || {
        let k = move || g();
        k()
    };
    println!("deep {}", h().0);
    // never called: the environment is dropped with the outer closure
    let f = Fd(12);
    let g = move || f;
    let h = move || g();
    drop(h);
    // a boxed FnOnce that calls one
    let f = Fd(13);
    let g = move || f;
    let b: Box<dyn FnOnce() -> Fd> = Box::new(move || g());
    println!("boxed {}", b().0);
    // through a thread
    let f = Fd(14);
    let g = move || f;
    let t = std::thread::spawn(move || g().0);
    println!("thread {}", t.join().unwrap());
}
fn main() {
    deep();
    // called from inside another closure, which captures it
    let f = Fd(1);
    let g = move || f;
    let h = move || g();
    let back = h();
    println!("back {}", back.0);
    // a closure given to a closure
    let f = Fd(2);
    let g = move || f;
    let run = |c| apply(c);
    println!("ran {}", run(g).0);
    // in an Option, taken and called by a closure's parameter
    let f = Fd(3);
    let mut slot = Some(move || f);
    let got = slot.take().map(|c| c());
    println!("got {}", got.unwrap().0);
    // a field, an opaque result, a tuple's part
    let f = Fd(4);
    println!("held {}", Holder { f: move || f }.run().0);
    println!("made {}", make(5)().0);
    let f = Fd(6);
    let pair = (move || f, 1u8);
    let (c, _) = pair;
    println!("pair {}", c().0);
    // twice through references is not allowed; a clone-free loop of jobs
    let mut jobs = Vec::new();
    for k in 7..9 {
        let f = Fd(k);
        jobs.push(move || f);
    }
    for j in jobs {
        println!("job {}", j().0);
    }
    println!("end");
}
