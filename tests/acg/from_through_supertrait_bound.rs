trait UInt: Copy + From<u8> + From<bool> + PartialEq + std::fmt::Debug {}
impl UInt for u32 {}
impl UInt for u64 {}
fn a<T: From<u8>>() -> T {
    T::from(7)
}
fn b<T: UInt>() -> T {
    T::from(8)
}
trait Fl {
    type Sig: UInt;
    fn zero() -> Self::Sig {
        Self::Sig::from(0)
    }
    fn is_zero(x: Self::Sig) -> bool {
        x != Self::Sig::from(0)
    }
}
impl Fl for f32 {
    type Sig = u32;
}
impl Fl for f64 {
    type Sig = u64;
}
fn c<F: Fl>() -> F::Sig {
    F::Sig::from(9)
}
trait Identity: Sized + From<Self> {}
struct Value(u8);
impl Identity for Value {}
struct Caller;
impl Caller {
    fn apply<T: Identity>(x: T) -> T {
        T::from(x)
    }
}
fn main() {
    println!("{} {}", a::<u32>(), a::<u64>());
    println!("{} {}", b::<u32>(), b::<u64>());
    println!("{} {}", <f32 as Fl>::zero(), <f64 as Fl>::zero());
    println!("{} {}", <f32 as Fl>::is_zero(3), <f64 as Fl>::is_zero(0));
    println!("{} {}", c::<f32>(), c::<f64>());
    println!("{}", Caller::apply(Value(4)).0);
}
