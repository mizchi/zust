// A block's own item beside an outer block's glob of an enum with a variant of that name (#479 review): the item's
// in its block, the glob's elsewhere
#[allow(dead_code)]
#[derive(Clone, Copy)]
enum A { X = 1, Y = 3 }
#[allow(dead_code)]
#[derive(Clone, Copy)]
enum B { X = 2, Y = 4 }
fn main() {
    use A::*;
    {
        const X: u8 = 7;
        println!("{} {}", X, Y as u8);
    }
    {
        #[allow(non_snake_case)]
        fn Y() -> u8 { 9 }
        println!("{}", Y());
    }
    println!("{} {}", X as u8, Y as u8);
}
