// A Vec for a program's own `I: Iterator` (rustc's E0277, "`Vec<u8>` is not an iterator"): the prelude's `zip` /
// `extend` take one, as std's IntoIterator does, but not a bound the program writes
fn total<I: Iterator<Item = u8>>(i: I) -> u8 {
    i.sum()
}
fn main() {
    println!("{}", total(vec![1u8, 2]));
}
