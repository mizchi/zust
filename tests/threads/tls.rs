// thread_local!: each thread has its own value, made at its first use there; a spawned thread's values are dropped
// when it ends (newest first), before its join returns
use std::cell::{Cell, RefCell};
use std::thread::{self, LocalKey};

struct D(u32);
impl Drop for D {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn init() -> u32 { 1 }

fn __zust_tls_input() -> u32 { 0 }

thread_local! {
    static N: Cell<u32> = Cell::new(init() + __zust_tls_input());
    static V: RefCell<Vec<u32>> = RefCell::new(Vec::new());
    static A: RefCell<Option<D>> = RefCell::new(None);
    static B: RefCell<Option<D>> = RefCell::new(None);
}

static KEY: &LocalKey<Cell<u32>> = &N;

fn increment(key: &'static LocalKey<Cell<u32>>, amount: u32) -> u32 {
    let before = key.get();
    key.set(before + amount);
    before
}

fn main() {
    KEY.set(10);
    V.with_borrow_mut(|v| v.push(0));
    let hs: Vec<_> = (1..5u32)
        .map(|k| {
            thread::spawn(move || {
                let before = increment(&N, k);
                for i in 0..k {
                    V.with_borrow_mut(|v| v.push(i));
                }
                (before, N.get(), V.with_borrow(|v| v.len()))
            })
        })
        .collect();
    for h in hs {
        println!("{:?}", h.join().unwrap());
    }
    let h = thread::spawn(|| {
        A.with(|a| *a.borrow_mut() = Some(D(1)));
        B.with(|b| *b.borrow_mut() = Some(D(2)));
        println!("child ends");
    });
    h.join().unwrap();
    println!("joined");
    println!("main {} {:?}", N.get(), V.with_borrow(|v| v.clone()));
}
