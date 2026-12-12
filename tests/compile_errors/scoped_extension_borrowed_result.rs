mod loan {
    pub trait Loan { fn loan(&self) -> &u32; }
    impl Loan for u32 { fn loan(&self) -> &u32 { self } }
    pub mod hidden {
        pub trait Lend { fn loan(&self) -> &Self; }
        impl<T> Lend for T { fn loan(&self) -> &Self { self } }
    }
}
use loan::Loan as _;
fn leak(x: &u32) -> &'static u32 { (*x).loan() }
fn main() { println!("{}", leak(&3)); }
