// A generic impl for Arc whose bound does not hold of this instance (`impl<P: PrefilterI + ?Sized> PrefilterI for
// Arc<P>` on an `Arc<dyn Strategy>`) gives it no method: the probe goes on to the trait object's
// (regex-automata's `self.imp.strat.memory_usage()`); an `Arc<M>` with `M: PrefilterI` takes the impl's
use std::sync::Arc;
trait PrefilterI {
    fn memory_usage(&self) -> usize;
}
impl<P: PrefilterI + ?Sized> PrefilterI for Arc<P> {
    fn memory_usage(&self) -> usize {
        (**self).memory_usage() + 1000
    }
}
trait Strategy {
    fn memory_usage(&self) -> usize;
}
struct Core(usize);
impl Strategy for Core {
    fn memory_usage(&self) -> usize {
        self.0
    }
}
struct M;
impl PrefilterI for M {
    fn memory_usage(&self) -> usize {
        7
    }
}
fn main() {
    let s: Arc<dyn Strategy> = Arc::new(Core(42));
    let p: Arc<M> = Arc::new(M);
    println!("{} {}", s.memory_usage(), p.memory_usage());
}
