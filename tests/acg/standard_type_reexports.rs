mod source {
    pub use core::sync::atomic::Ordering;
}

mod facade {
    pub use super::source::Ordering as MemoryOrder;
}

mod consumer {
    use super::facade::MemoryOrder;

    pub fn order() -> MemoryOrder {
        MemoryOrder::SeqCst
    }
}

fn main() {
    assert_eq!(consumer::order(), source::Ordering::SeqCst);
    assert_eq!(1.cmp(&2), core::cmp::Ordering::Less);
}
