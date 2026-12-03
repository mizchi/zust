// A macro-written local item may keep attributes on a second hoisting pass.
trait Value {
    fn value() -> u32;
}
macro_rules! impl_value {
    ($t:ty) => {
        impl Value for $t {
            fn value() -> u32 {
                fn go(x: u32) -> u32 {
                    if x < 4 {
                        return x;
                    }
                    #[cfg(not(any()))]
                    #[inline]
                    fn guess(x: u32) -> u32 { x - 1 }
                    #[cfg(any())]
                    #[inline]
                    fn guess(x: u32) -> u32 { x + 1 }
                    guess(x)
                }
                go(7)
            }
        }
    }
}
impl_value!(u32);

fn main() {
    println!("{}", u32::value());
}
