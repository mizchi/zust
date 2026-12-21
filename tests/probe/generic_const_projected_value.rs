trait Helper {
    type Init;
    const INIT: Self::Init;
    const SECOND: Self::Init;
}
struct Set<T>(T);
impl<T> Helper for Set<T> {
    type Init = u32;
    const INIT: <Self as Helper>::Init = 42;
    const SECOND: Self::Init = Self::INIT;
}
fn main() {
    println!("{}", <Set<u8> as Helper>::SECOND);
}
