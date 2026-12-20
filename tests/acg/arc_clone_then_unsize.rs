use std::sync::Arc;
trait Action {
    fn run(&self) -> u8;
}
struct A(u8);
impl Action for A {
    fn run(&self) -> u8 {
        self.0
    }
}
fn run(a: Arc<dyn Action>) -> u8 {
    a.run()
}
fn main() {
    let a = Arc::new(A(3));
    let b = Arc::clone(&a);
    let r = run(b);
    println!("{} {}", a.0, r);
}
