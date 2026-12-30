// `println!(..)`, `format!(..)` and `assert!(..)` as a block's value: what their arguments make goes away with the
// macro, before the block's variables
use std::cell::RefCell;

struct Noisy(&'static str, u8);
impl Drop for Noisy {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
impl Noisy {
    fn get(&self) -> u8 {
        self.1
    }
}
fn made() -> Noisy {
    Noisy("made", 3)
}

fn print() {
    let _own = Noisy("own", 0);
    println!("{}", made().1)
}
fn text() -> String {
    let _own = Noisy("own", 0);
    format!("{} {}", made().get(), 1)
}
fn check() {
    let _own = Noisy("own", 0);
    assert!(made().1 == 3)
}
fn check_with_message() {
    let _own = Noisy("own", 0);
    debug_assert!(made().get() == 3, "{}", made().1)
}
fn inner() {
    let _own = Noisy("own", 0);
    let n = {
        let _in = Noisy("in", 1);
        format!("{}", made().1)
    };
    println!("{}", n);
    unsafe {
        let _in = Noisy("in", 1);
        print!("{}\n", made().1)
    }
}
fn cell() {
    let r = RefCell::new(Noisy("cell", 7));
    r.borrow_mut().1 += 1;
    if r.borrow().1 == 8 {
        println!("{}", r.borrow().1)
    } else {
        println!("{}", r.borrow_mut().get())
    }
}
fn cell_at_the_end() {
    let r = RefCell::new(vec![4u8, 5]);
    println!("{}", r.borrow()[1])
}
fn cell_in_a_closure() {
    let f = |n: u8| {
        let r = std::sync::Mutex::new(Noisy("lock", n));
        println!("{}", r.lock().unwrap().1)
    };
    f(9)
}
fn value() -> u8 {
    let n = Noisy("own", 2);
    let v = n.get() + made().get();
    (println!("{}", made().get()));
    v
}

fn main() {
    print();
    println!("{}", text());
    check();
    check_with_message();
    inner();
    cell();
    cell_at_the_end();
    cell_in_a_closure();
    println!("{}", value());
}
