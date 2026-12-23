use std::{rc::Rc, sync::Arc};
struct Data(i32);
impl Data {
    fn read(self: &Arc<Rc<Box<Self>>>) -> i32 {
        self.0
    }
}
trait View {
    fn bytes(self: &Box<Rc<Self>>) -> &[u8];
}
impl View for Vec<u8> {
    fn bytes(self: &Box<Rc<Self>>) -> &[u8] {
        &***self
    }
}
struct Tail<T: ?Sized>(T);
impl Tail<[u8]> {
    fn last_byte(self: Rc<Self>) -> u8 {
        self.0[self.0.len() - 1]
    }
}
fn main() {
    let owner = Arc::new(Rc::new(Box::new(Data(42))));
    println!("{} {}", owner.read(), owner.read());
    assert_eq!(Box::new(Rc::new(vec![1u8, 2])).bytes(), &[1, 2]);
    let tail = Rc::new(Tail([7u8, 9])) as Rc<Tail<[u8]>>;
    println!("{}", tail.last_byte());
}
