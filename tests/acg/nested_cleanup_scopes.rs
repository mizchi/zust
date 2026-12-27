use std::panic::catch_unwind;

struct Mark(u32);
impl Drop for Mark {
    fn drop(&mut self) {
        println!("{} {}", self.0, std::thread::panicking());
    }
}

fn visit(n: u32, fail: bool) {
    let _a = Mark(n);
    if fail {
        panic!("leave");
    }
}

fn nested() {
    let _before = Mark(1);
    assert!(catch_unwind(|| visit(2, true)).is_err());
    let _after = Mark(3);
}

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    // Run the same code before the first catch, within a catch whose
    // list starts empty, and after returning to an uncaught scope.
    nested();
    assert!(catch_unwind(|| {
        nested();
        visit(4, true);
    })
    .is_err());
    visit(5, false);
}
