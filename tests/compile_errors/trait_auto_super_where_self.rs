use std::rc::Rc;
trait Share where Self: Sync {}
impl Share for Rc<u8> {}
fn main() {}
