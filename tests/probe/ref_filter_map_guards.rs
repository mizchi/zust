use std::cell::{Ref, RefCell, RefMut};
fn main() {
    let cell = RefCell::new(vec![3u32, 5]);
    {
        let mut guard = RefMut::filter_map(cell.borrow_mut(), |v| v.get_mut(1)).unwrap();
        *guard = 9;
        println!("{} {}", *guard, cell.try_borrow().is_err());
    }
    {
        let guard = RefMut::filter_map(cell.borrow_mut(), |v| v.get_mut(3)).unwrap_err();
        println!("{} {}", guard[1], cell.try_borrow().is_err());
    }
    {
        let guard = Ref::filter_map(cell.borrow(), |v| v.get(1)).unwrap();
        println!("{} {}", *guard, cell.try_borrow_mut().is_err());
    }
    println!("{}", cell.try_borrow_mut().is_ok());
}
