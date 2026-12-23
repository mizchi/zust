struct Item(i32);

impl Drop for Item {
    fn drop(&mut self) {
        println!("drop {}", self.0);
        if self.0 == 3 {
            panic!("during parameter cleanup");
        }
    }
}

fn unpack((_first, _): (Item, Item), (_, _last): (Item, Item)) {}

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    let result = std::panic::catch_unwind(|| unpack((Item(1), Item(2)), (Item(3), Item(4))));
    assert!(result.is_err());

    let unpack = |(_, _second): (Item, Item), _other: Item| {};
    unpack((Item(5), Item(6)), Item(7));
    let (_local, _) = (Item(8), Item(9));
}
