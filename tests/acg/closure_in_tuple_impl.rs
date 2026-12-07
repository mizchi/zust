// A closure in a method of a generic impl for a tuple: its struct's name starts with the impl's self type's
// (`#tuple2::go::{closure#0}`), and it is a closure, not a tuple of its captures and its result (std's
// `impl ToSocketAddrs for (&str, u16)`, tokio's `lookup_host`, #743)
trait Go {
    fn go(&self) -> u32;
}

impl<T: Into<u32> + Copy> Go for (T, u16) {
    fn go(&self) -> u32 {
        let a: u32 = self.0.into();
        let b = self.1 as u32;
        let c = move || a * 1000 + b;
        call(c)
    }
}

fn call<F: FnOnce() -> u32>(f: F) -> u32 {
    f()
}

fn main() {
    let t: (u32, u32) = (5, 6);
    println!("{} {} {:?}", (1u8, 2u16).go(), (3u16, 4u16).go(), t);
}
