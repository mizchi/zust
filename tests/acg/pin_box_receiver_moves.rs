use std::pin::Pin;
struct Noisy(u32);
impl Drop for Noisy {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
struct L {
    n: Noisy,
}
impl L {
    fn run(self: Pin<Box<Self>>) -> u32 {
        self.n.0
    }
}
trait Run {
    fn consume(self: Pin<Box<Self>>) -> u32;
}
impl Run for L {
    fn consume(self: Pin<Box<Self>>) -> u32 {
        self.n.0
    }
}
struct Holder {
    value: Pin<Box<L>>,
    other: Noisy,
}
fn call(l: Pin<Box<L>>) -> u32 {
    l.run()
}
fn make(n: u32) -> Pin<Box<L>> {
    Box::pin(L { n: Noisy(n) })
}
fn main() {
    let l = Box::pin(L { n: Noisy(7) });
    let v = l.run();
    println!("ret {}", v);
    let m = make(8);
    println!("ret {}", L::run(m));
    println!("ret {}", Box::pin(L { n: Noisy(9) }).run());
    let l = make(10);
    println!("ret {}", { l }.run());
    println!("ret {}", call(make(11)));
    let h = Holder {
        value: make(12),
        other: Noisy(20),
    };
    println!("ret {}", h.value.run());
    let l = make(13);
    println!("ret {}", l.consume());
    println!(
        "ret {}",
        Holder {
            value: make(14),
            other: Noisy(21)
        }
        .value
        .run()
    );
    println!("end");
}
