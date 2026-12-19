use std::task::{Context, Poll, Waker};

#[async_trait::async_trait]
trait Catalog {
    async fn count(&self) -> u8;
}

struct DefaultCatalog(u8);

#[async_trait::async_trait]
impl Catalog for DefaultCatalog {
    async fn count(&self) -> u8 {
        self.0
    }
}

fn main() {
    let catalog: &dyn Catalog = &DefaultCatalog(7);
    let mut pending = catalog.count();
    let mut context = Context::from_waker(Waker::noop());
    assert!(matches!(
        pending.as_mut().poll(&mut context),
        Poll::Ready(7)
    ));
}
