use std::{cell::RefCell, rc::Rc};
fn choose<T>(read: Box<dyn Fn((&i32, &(String, bool))) -> T>) -> T {
    read((&3, &(String::from("abc"), true)))
}
fn main() {
    let item = choose(Box::new(|(n, &(ref s, yes))| (*n, s.clone(), yes)));
    println!("{} {} {}", item.0, item.1, item.2);
    let add: Rc<RefCell<dyn FnMut(u16) -> _>> = Rc::new(RefCell::new(|n| n as usize + 1));
    assert_eq!(add.borrow_mut()(8), 9);
}
