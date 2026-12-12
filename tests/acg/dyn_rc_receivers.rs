use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

trait Factory {
    fn make(self: Arc<Self>, bias: u32) -> u32;
    fn make_local(self: Rc<Self>, bias: u32) -> u32;
}

struct Fixed {
    base: u32,
    drops: Arc<AtomicUsize>,
}

impl Factory for Fixed {
    fn make(self: Arc<Self>, bias: u32) -> u32 {
        self.base + bias
    }

    fn make_local(self: Rc<Self>, bias: u32) -> u32 {
        self.base + bias
    }
}

impl Drop for Fixed {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

#[allow(unreachable_code)]
fn abandon(factory: Arc<dyn Factory>) {
    factory.make(return);
}

fn main() {
    let drops = Arc::new(AtomicUsize::new(0));
    let factory: Arc<dyn Factory> = Arc::new(Fixed { base: 17, drops: drops.clone() });
    assert_eq!(factory.clone().make(5), 22);
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    assert_eq!(factory.make(2), 19);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    let local: Rc<dyn Factory> = Rc::new(Fixed { base: 29, drops: drops.clone() });
    assert_eq!(local.clone().make_local(7), 36);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(local.make_local(1), 30);
    assert_eq!(drops.load(Ordering::SeqCst), 2);

    abandon(Arc::new(Fixed { base: 0, drops: drops.clone() }));
    assert_eq!(drops.load(Ordering::SeqCst), 3);
}
