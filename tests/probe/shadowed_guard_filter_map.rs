use std::cell::RefCell;
struct Ref;
struct RefMut;
fn main() {
    let v = RefCell::new((2u32, 3u32));
    let r = std::cell::Ref::filter_map(v.borrow(), |x| Some(&x.0))
        .ok()
        .unwrap();
    println!("{}", *r);
    drop(r);
    let mut r = std::cell::RefMut::filter_map(v.borrow_mut(), |x| Some(&mut x.1))
        .ok()
        .unwrap();
    *r += 1;
    println!("{}", *r);
}
