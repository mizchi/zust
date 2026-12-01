// A glob written through `self::` of an enum whose variant another enum shares as a tuple variant (regex-syntax's
// `use self::ClassAsciiKind::*;` beside `ClassSetItem::Ascii(..)`)
mod ast {
    #[derive(Debug)]
    pub struct ClassAscii(pub u8);
    #[derive(Debug)]
    pub enum ClassSetItem {
        /// An empty item.
        Empty(u8),
        /// An ASCII class.
        Ascii(ClassAscii),
    }
    #[derive(Debug, Clone, Copy)]
    pub enum ClassAsciiKind { Alnum, Ascii, Blank }
    impl ClassAsciiKind {
        pub fn from_name(name: &str) -> Option<ClassAsciiKind> {
            use self::ClassAsciiKind::*;
            match name {
                "alnum" => Some(Alnum),
                "ascii" => Some(Ascii),
                "blank" => Some(Blank),
                _ => None,
            }
        }
    }
    pub fn item() -> ClassSetItem { ClassSetItem::Ascii(ClassAscii(3)) }
}
fn main() {
    println!("{:?} {:?} {:?}", ast::ClassAsciiKind::from_name("ascii"), ast::item(), ast::ClassSetItem::Empty(1));
}
