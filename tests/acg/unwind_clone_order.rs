use std::panic::catch_unwind;
use std::rc::Rc;

struct Item(u8, Rc<()>);
impl Clone for Item {
    fn clone(&self) -> Self {
        if self.0 == 3 { panic!("clone"); }
        Item(self.0 + 10, self.1.clone())
    }
}
impl Drop for Item {
    fn drop(&mut self) {
        println!("{} {}", self.0, std::thread::panicking());
    }
}

fn main() {
    std::panic::set_hook(Box::new(|_| println!("hook")));
    let live = Rc::new(());
    let x = (Item(1, live.clone()), Item(2, live.clone()), Item(3, live.clone()));
    let caught = catch_unwind(move || { let _ = x.clone(); });
    assert!(caught.is_err());
    println!("tuple {}", Rc::strong_count(&live));
    let a = [Item(1, live.clone()), Item(2, live.clone()), Item(3, live.clone())];
    let caught = catch_unwind(move || { let _ = a.clone(); });
    assert!(caught.is_err());
    println!("array {}", Rc::strong_count(&live));
}
