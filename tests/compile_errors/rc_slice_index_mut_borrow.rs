use std::rc::Rc;
fn main() {
    let mut a: Rc<[u8]> = Rc::from(vec![1u8]);
    let r = &mut a[0];
    *r = 1;
}
