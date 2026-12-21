use std::rc::Rc;
fn main() {
    let v = Rc::new(String::from("kept"));
    let p = Rc::into_raw(v);
    unsafe {
        Rc::increment_strong_count(p);
        let first = Rc::from_raw(p);
        println!("{} {}", first.as_ref(), Rc::strong_count(&first));
        Rc::decrement_strong_count(p);
        println!("{} {}", first.as_ref(), Rc::strong_count(&first));
    }
}
