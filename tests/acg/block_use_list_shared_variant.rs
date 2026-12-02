// A block's `use E::{A, B};` of a variant another enum shares (chrono's strftime: Item::Space beside Pad::Space)
mod format {
    pub mod strftime {
        use super::Item;
        pub fn parse(r: &str) -> Item<'_> {
            use Item::{Literal, Space};
            if r.starts_with(' ') { Space(r) } else { Literal(r) }
        }
    }
    #[derive(Debug)]
    pub enum Pad { Zero, Space }
    #[derive(Debug)]
    pub enum Item<'a> { Literal(&'a str), Space(&'a str), Pad(Pad) }
}
fn main() {
    println!("{:?} {:?}", format::strftime::parse(" x"), format::strftime::parse("y"));
    let _ = format::Item::Pad(format::Pad::Zero);
    let _ = format::Pad::Space;
}
