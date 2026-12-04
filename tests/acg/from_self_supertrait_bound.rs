trait Identity: Sized + From<Self> {
    fn same(self) -> Self { Self::from(self) }
}
impl Identity for u32 {}
struct W;
impl W {
    fn go<T: Identity>(x: T) -> T { T::from(x) }
}
fn free<T: Identity>(x: T) -> T { T::from(x) }
trait Wide: Sized + From<u8> + From<Self> {}
impl Wide for u64 {}
struct V;
impl V {
    fn lit<T: Wide>() -> T { T::from(7) }
    fn own<T: Wide>(x: T) -> T { T::from(x) }
}
fn main() {
    println!("{} {} {}", W::go(3u32), free(4u32), 5u32.same());
    println!("{} {}", V::lit::<u64>(), V::own(9u64));
}
