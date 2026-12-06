// A closure whose body only does `let _ = self.x;` does not capture `self`
// (a fake read). Inlining the generic caller must still lower the read.
struct B {
    boxed: u32,
}

fn run<F: FnOnce() -> R, R>(f: F) -> R {
    f()
}

impl B {
    fn set(&mut self, v: u32) -> u32 {
        let r = run(|| {
            let _ = self.boxed;
            3
        });
        self.boxed = v;
        r
    }
}

fn main() {
    let mut b = B { boxed: 1 };
    let r = b.set(7);
    println!("{} {}", b.boxed, r);
}
