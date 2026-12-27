// The closure's call stores the capture's reference in another capture.
use std::cell::RefCell;
fn keep<'a>(r: &'a String, c: &RefCell<Vec<&'a String>>) -> usize {
    c.borrow_mut().push(r);
    1
}
fn f<'a>(o: &'a String) -> (Option<&'a String>, usize) {
    let v: RefCell<Vec<&String>> = RefCell::new(vec![]);
    let s = String::from("a");
    let r = (|| {
        let n = keep(&s, &v);
        if n > 4 {
            return None;
        }
        Some(o)
    })();
    drop(s);
    let l = v.borrow().len();
    (r, l)
}
fn main() {
    println!("{:?}", f(&"k".to_string()));
}
