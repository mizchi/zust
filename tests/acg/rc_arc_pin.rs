use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

fn main() {
    let a: Pin<Rc<u32>> = Rc::pin(5);
    let b: Pin<Arc<String>> = Arc::pin(String::from("x"));
    let c: Pin<Box<u32>> = Box::pin(7);
    println!("{} {} {}", a, b, c);
}
