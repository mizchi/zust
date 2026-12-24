use std::rc::{Rc, Weak};
use std::sync::Arc;
trait Get { fn get(&self) -> i32; }
impl Get for i32 { fn get(&self) -> i32 { *self } }

macro_rules! test_shared {
    ($owner:ident) => {{
        let items: $owner<[i32]> = $owner::new([1, 2, 3]);
        let copy = items.clone();
        let again = match <$owner<[i32; 2]>>::try_from(items) {
            Err(s) => s,
            Ok(_) => panic!("short"),
        };
        let fixed = match <$owner<[i32; 3]>>::try_from(again) {
            Ok(a) => a,
            Err(_) => panic!("length"),
        };
        println!("{} {}", fixed[2], $owner::strong_count(&copy));
        drop(fixed);
        println!("{}", $owner::strong_count(&copy));
    }}
}

fn main() {
    test_shared!(Rc);
    test_shared!(Arc);
    let b = <Box<[i32]>>::from([4, 5]);
    let b = <Box<[i32; 1]>>::try_from(b).err().unwrap();
    let fixed = <Box<[i32; 2]>>::try_from(b).ok().unwrap();
    println!("{}", fixed[0]);
    let n = Rc::new(42);
    let weak = Rc::downgrade(&n);
    let weak: Weak<dyn Get> = weak;
    println!("{}", weak.upgrade().unwrap().get());
    drop(n);
    println!("{}", weak.upgrade().is_none());
}
