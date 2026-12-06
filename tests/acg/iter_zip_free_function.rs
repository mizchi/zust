use std::iter::zip;

fn main() {
    let values = vec![7u16, 8, 9];
    for (a, b) in zip([2u8, 4], &values) {
        println!("{a} {b}");
    }
    let collected: Vec<_> = core::iter::zip(5..7, [1, 3]).collect();
    println!("{:?}", collected);
}
