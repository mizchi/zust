use std::sync::Arc;
trait A {}
impl A for u8 {}
fn main() {
    let a: [Arc<dyn A>; 2] = [Arc::new(1u8), Arc::new(2u8)];
    let v = a.clone().map(Some);
    println!("{}", v[0].is_some());
}
