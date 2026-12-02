// A block's `use E::{X};` beside another enum with a variant X: an item X of a block inside it is that block's own
enum E {
    X,
    Y,
}
enum F {
    X,
    Z,
}
fn main() {
    use E::{X};
    let e = X;
    {
        const X: u8 = 7;
        println!("{}", X);
    }
    println!("{}", matches!(e, E::X));
    let _ = (E::Y, F::X, F::Z);
}
