// A block's explicit import beside an outer block's glob of an enum with a variant of that name (#479 review): the
// import's, in its block and the ones inside it; the glob's elsewhere
#[allow(dead_code)]
#[derive(Clone, Copy)]
enum A { X = 1, Y = 3 }
#[allow(dead_code)]
#[derive(Clone, Copy)]
enum B { X = 2, Y = 4 }
fn f() -> u8 {
    use B::*;
    Y as u8
}
fn main() {
    use A::*;
    {
        use B::X;
        println!("{} {}", X as u8, { Y as u8 });
    }
    println!("{} {} {}", X as u8, Y as u8, f());
}
