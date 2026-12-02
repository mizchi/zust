// `Rc<dyn Send>` / `Arc<dyn Send + Sync>` / `Arc<dyn Debug>` built from an `Rc::new` / `Arc::new` (std's unsizing of its
// pointers), `{:?}` of one through the trait object's own fmt, and the values dropped where std drops them
use std::rc::Rc;
use std::sync::Arc;
use std::fmt::Debug;
struct D(u8);
impl Drop for D {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
fn main() {
    let a: Rc<dyn Send> = Rc::new(D(1));
    let _: Arc<dyn Send + Sync> = Arc::new(D(2));
    let b: Arc<dyn Debug> = Arc::new(5u8);
    let c = b.clone();
    println!("{:?} {}", c, Arc::strong_count(&b));
    let _ = a;
    let v: Vec<Arc<dyn Debug + Send + Sync>> = vec![Arc::new(1i32), Arc::new("x")];
    println!("{:?}", v);
}
