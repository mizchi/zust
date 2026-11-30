// A generic item's own parameter, and `stringify!`'s input, named like a variant two enums share, beside a glob
// (#479 review): the parameter is the item's, the input text
#[allow(dead_code)]
#[derive(Clone, Copy)]
enum A { X = 1, Y = 3 }
#[allow(dead_code)]
#[derive(Clone, Copy)]
enum B { X = 2, Y = 4 }
fn main() {
    use A::*;
    fn f<X>() -> usize { std::mem::size_of::<X>() }
    #[allow(non_camel_case_types)]
    struct W<Y> { y: Y }
    let w = W { y: 5u16 };
    println!("{} {} {}", f::<u64>(), w.y, std::mem::size_of::<W<u8>>());
    println!("{} {} {}", stringify!(X), X as u8, concat!("v", stringify!(Y)));
}
