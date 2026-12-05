// A closure written without `move` that gives a captured value away holds it by value: assigned through a pointer
// (tokio's `with_mut(|ptr| *ptr = stage)`), an argument of a method call, in a closure that is a struct's field
// or `AssertUnwindSafe`'s, and in one that also assigns a field of the capture before it passes it on.
struct Cell2<T>(std::cell::UnsafeCell<T>);
impl<T> Cell2<T> {
    fn with_mut<R>(&self, f: impl FnOnce(*mut T) -> R) -> R {
        f(self.0.get())
    }
}
enum Stage {
    Running(String),
    Finished(Vec<u8>),
    Consumed,
}
struct Core {
    stage: Cell2<Stage>,
    waker: Cell2<Option<String>>,
}
impl Core {
    unsafe fn set_stage(&self, stage: Stage) {
        self.stage.with_mut(|ptr| *ptr = stage);
    }
    unsafe fn set_waker(&self, waker: Option<String>) {
        self.waker.with_mut(|ptr| {
            *ptr = waker;
        });
    }
    fn store(&self, output: Vec<u8>) {
        unsafe { self.set_stage(Stage::Finished(output)) }
    }
}
fn store_output(core: &Core, output: Vec<u8>) {
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        core.store(output);
    }));
    println!("{}", res.is_ok());
}
struct Core2(std::cell::RefCell<Vec<u8>>);
impl Core2 {
    fn store(&self, v: Vec<u8>) {
        *self.0.borrow_mut() = v;
    }
}
fn run2<R>(f: impl FnOnce() -> R) -> R {
    f()
}
struct W<F>(F);
struct Core3 {
    lifo: bool,
    polls: u32,
    log: Vec<String>,
}
struct Cx {
    core: std::cell::RefCell<Option<Box<Core3>>>,
}
fn budget<R>(f: impl FnOnce() -> R) -> R {
    f()
}
impl Cx {
    fn run_task(&self, mut core: Box<Core3>, limit: u32) -> std::ops::ControlFlow<Box<Core3>, u32> {
        budget(|| {
            core.polls += 1;
            if core.polls >= limit {
                core.lifo = false;
                core.log.push("capped".to_string());
                return std::ops::ControlFlow::Break(core);
            }
            core.log.push("stored".to_string());
            let n = core.polls;
            *self.core.borrow_mut() = Some(core);
            std::ops::ControlFlow::Continue(n)
        })
    }
}
fn consume(v: Vec<u8>, total: &mut usize) {
    *total += v.len();
}
fn main() {
    {
        let c = Core { stage: Cell2(std::cell::UnsafeCell::new(Stage::Running("a".to_string()))), waker: Cell2(std::cell::UnsafeCell::new(None)) };
        unsafe {
            c.set_stage(Stage::Finished(vec![1, 2]));
            c.set_waker(Some("w".to_string()));
        }
        store_output(&c, vec![3, 4, 5]);
        let n = c.stage.with_mut(|p| match unsafe { &*p } {
            Stage::Running(s) => s.len(),
            Stage::Finished(v) => v.len() + 10,
            Stage::Consumed => 0,
        });
        let w = c.waker.with_mut(|p| unsafe { (*p).clone() });
        println!("{n} {w:?}");
    }
    {
        let core = Core2(std::cell::RefCell::new(vec![]));
        let output = vec![1u8, 2, 3];
        run2(|| {
            core.store(output);
        });
        println!("{:?}", core.0.borrow());
        let output = vec![4u8];
        let w = W(|| {
            core.store(output);
        });
        (w.0)();
        println!("{:?}", core.0.borrow());
        let output = vec![5u8];
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            core.store(output);
        }));
        println!("{:?} {}", core.0.borrow(), r.is_ok());
    }
    let cx = Cx { core: std::cell::RefCell::new(None) };
    let core = Box::new(Core3 { lifo: true, polls: 0, log: vec![] });
    match cx.run_task(core, 3) {
        std::ops::ControlFlow::Continue(n) => println!("continue {n}"),
        std::ops::ControlFlow::Break(c) => println!("break {}", c.polls),
    }
    let core = cx.core.borrow_mut().take().unwrap();
    println!("{} {} {:?}", core.lifo, core.polls, core.log);
    match cx.run_task(core, 2) {
        std::ops::ControlFlow::Continue(n) => println!("continue {n}"),
        std::ops::ControlFlow::Break(c) => println!("break {} {} {:?}", c.polls, c.lifo, c.log),
    }
    println!("{}", cx.core.borrow().is_none());
    // a capture the closure passes on, beside one it assigns
    let mut total = 0usize;
    let mut count = 0u32;
    let v = vec![1u8, 2, 3];
    budget(|| {
        count += 1;
        consume(v, &mut total);
    });
    println!("{total} {count}");
}
