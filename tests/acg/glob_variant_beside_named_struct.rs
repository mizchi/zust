// A glob-imported unit variant beside a struct of the same name with named fields (tokio's batch_semaphore:
// `use Ordering::*;` and `struct Acquire<'a> { .. }`): as a value the name is the variant, as a type the struct.
// Another module's `Acquire` makes the modules' items renamed apart
mod sem {
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering::*;
    pub struct Acquire<'a> { pub s: &'a Sem, pub n: usize }
    pub struct Sem { pub permits: AtomicUsize }
    impl Sem {
        pub fn available(&self) -> usize { self.permits.load(Acquire) }
        pub fn acquire(&self, n: usize) -> Acquire<'_> { Acquire { s: self, n } }
        pub fn add(&self, n: usize) { self.permits.fetch_add(n, Release); }
    }
}
mod other { pub struct Acquire { pub k: u8 } pub fn k() -> u8 { Acquire { k: 7 }.k } }
fn main() {
    let s = sem::Sem { permits: std::sync::atomic::AtomicUsize::new(3) };
    s.add(2);
    let a = s.acquire(1);
    println!("{} {} {}", s.available(), a.n + a.s.available(), other::k());
}
