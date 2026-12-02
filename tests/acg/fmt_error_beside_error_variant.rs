// `fmt::Error` as a value beside an enum of the program's with an `Error` variant: std's fmt::Error, not that variant
// (chrono's formatting.rs, `Item::Error => Err(fmt::Error)`)
use std::fmt::{self, Write};
enum Item<'a> {
    Literal(&'a str),
    Error,
}
fn write_to(items: &[Item], w: &mut String) -> fmt::Result {
    for item in items {
        match *item {
            Item::Literal(s) => w.write_str(s),
            Item::Error => Err(fmt::Error),
        }?;
    }
    Ok(())
}
fn main() {
    let mut s = String::new();
    println!("{:?} {:?} {}", write_to(&[Item::Literal("a")], &mut s), write_to(&[Item::Error], &mut s), s);
}
