use std::sync::Arc;
struct M<T>(T);
impl<T: Clone> M<T> {
    fn own(self: Arc<Self>) -> T { self.0.clone() }
    fn try_own(self: Arc<Self>) -> Option<T> { Some(self.own()) }
}
fn g<T: Clone>(m: Arc<M<T>>) -> T { m.own() }
fn main() { println!("{} {:?}", g(Arc::new(M(3u8))), Arc::new(M(4u8)).try_own()); }
