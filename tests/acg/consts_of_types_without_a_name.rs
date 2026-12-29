// The constants of a trait that is implemented for types without a name of their own: fn pointers, raw pointers, boxes,
// tuples, arrays, slices, objects and references.
trait Shape {
    const RANK: usize;
    const NEXT: usize = Self::RANK + 1;
    const LABEL: &'static str = "plain";
}

trait Object {}
trait Other {}

impl Shape for fn(u8) {
    const RANK: usize = 1;
}
impl Shape for fn(u16) -> u8 {
    const RANK: usize = 2;
}
impl Shape for *const u8 {
    const RANK: usize = 3;
}
impl Shape for *mut u8 {
    const RANK: usize = 4;
}
impl Shape for Box<u8> {
    const RANK: usize = 5;
}
impl Shape for Box<u16> {
    const RANK: usize = 6;
    const LABEL: &'static str = "boxed";
}
impl Shape for (u8,) {
    const RANK: usize = 7;
}
impl Shape for (u8, u16) {
    const RANK: usize = 8;
}
impl Shape for () {
    const RANK: usize = 9;
}
impl Shape for [u8; 2] {
    const RANK: usize = 10;
}
impl Shape for [u8] {
    const RANK: usize = 11;
}
impl Shape for str {
    const RANK: usize = 12;
}
impl Shape for dyn Object {
    const RANK: usize = 13;
}
impl Shape for dyn Other {
    const RANK: usize = 14;
}
impl<T: Shape + ?Sized> Shape for &T {
    const RANK: usize = T::RANK * 100;
}
impl<T: Shape, const N: usize> Shape for [[T; N]; 1] {
    const RANK: usize = T::RANK * 1000 + N;
}

type Boxed = Box<u16>;
type Call = fn(u8);

fn rank<T: Shape + ?Sized>() -> (usize, usize, &'static str) {
    (T::RANK, T::NEXT, T::LABEL)
}

fn is_pair(n: usize) -> bool {
    match n {
        <(u8, u16)>::RANK => true,
        _ => false,
    }
}

const SUM: usize = <fn(u8) as Shape>::RANK + <*const u8 as Shape>::RANK + <Box<u8> as Shape>::RANK;

fn main() {
    println!("{:?} {:?}", rank::<fn(u8)>(), rank::<fn(u16) -> u8>());
    println!("{:?} {:?}", rank::<*const u8>(), rank::<*mut u8>());
    println!("{:?} {:?}", rank::<Box<u8>>(), rank::<Box<u16>>());
    println!("{:?} {:?} {:?}", rank::<(u8,)>(), rank::<(u8, u16)>(), rank::<()>());
    println!("{:?} {:?} {:?}", rank::<[u8; 2]>(), rank::<[u8]>(), rank::<str>());
    println!("{:?} {:?}", rank::<dyn Object>(), rank::<dyn Other>());
    println!("{:?} {:?} {:?}", rank::<&str>(), rank::<&&(u8,)>(), rank::<[[*const u8; 4]; 1]>());
    println!("{} {}", <fn(u8)>::RANK, <fn(u16) -> u8 as Shape>::NEXT);
    println!("{} {}", <*const u8>::NEXT, <*mut u8 as Shape>::RANK);
    println!("{} {} {}", <Box<u8>>::RANK, Boxed::RANK, <Boxed as Shape>::LABEL);
    println!("{} {}", Call::RANK, Call::NEXT);
    println!("{} {} {}", <(u8,)>::RANK, <(u8, u16)>::NEXT, <()>::RANK);
    println!("{} {} {}", <[u8; 2]>::NEXT, <[u8]>::RANK, <str>::NEXT);
    println!("{} {}", <dyn Object>::RANK, <dyn Other as Shape>::NEXT);
    println!("{} {}", <&'static str>::RANK, <&'static [u8] as Shape>::NEXT);
    println!("{} {}", SUM, [0u8; <*mut u8 as Shape>::RANK].len());
    println!("{} {}", [0u8; <&'static (u8,) as Shape>::RANK].len(), [1u8; <[u8; 2]>::RANK].len());
    println!("{} {}", is_pair(8), is_pair(7));
    println!("{} {}", (|| <()>::NEXT)(), (|| <&'static str as Shape>::RANK)());
}
