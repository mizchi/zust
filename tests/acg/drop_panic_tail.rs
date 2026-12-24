struct Item(u8);

impl Drop for Item {
    fn drop(&mut self) {
        println!("drop {} {}", self.0, std::thread::panicking());
        if self.0 == 1 {
            panic!("during drop");
        }
    }
}

fn check(f: impl FnOnce() + std::panic::UnwindSafe) {
    assert!(std::panic::catch_unwind(f).is_err());
}

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    check(|| drop([Item(0), Item(1), Item(2)]));
    check(|| drop(vec![Item(1), Item(2), Item(3)]));
    check(|| drop((Item(1), Item(2), Item(3))));
    check(|| {
        let mut first = Item(1);
        println!("replacing {}", first.0);
        let second = Item(2);
        first = second;
        drop(first);
    });
    let mut pair = (Item(1), Item(3));
    check(std::panic::AssertUnwindSafe(|| {
        pair.0 = Item(2);
    }));
    assert_eq!(pair.0.0, 2);
}
