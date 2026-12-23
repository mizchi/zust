use std::panic::{catch_unwind, set_hook};

struct Item(u8);

impl Drop for Item {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

impl Clone for Item {
    fn clone(&self) -> Self {
        if self.0 == 3 {
            panic!("third");
        }
        Item(self.0 + 10)
    }
}

fn main() {
    set_hook(Box::new(|_| {}));
    let item = Item(0);
    let empty = [item; 0];
    println!("empty {}", empty.len());

    let tuple = (Item(1), Item(2), Item(3));
    assert!(catch_unwind(|| { let _copy = tuple.clone(); }).is_err());
    println!("tuple");
    let array = [Item(1), Item(2), Item(3)];
    assert!(catch_unwind(|| { let _copy = array.clone(); }).is_err());
    println!("array");
    let ok = [Item(4), Item(5)];
    let copy = ok.clone();
    assert!(catch_unwind(|| panic!("after success")).is_err());
    println!("success");
    drop(copy);
}
