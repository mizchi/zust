// Comparison traits by a path through std's cmp module: `cmp::PartialEq::eq(..)` of a `use core::cmp`,
// `core::cmp::Ord::cmp(..)` and `std::cmp::PartialOrd::partial_cmp(..)`, on derived and hand-written impls
use core::cmp;
#[derive(Copy, Clone, Debug, PartialOrd, Ord, PartialEq, Eq)]
pub enum Prefix<'a> {
    Verbatim(&'a [u8]),
    Disk(u8),
}
#[derive(Copy, Clone, Debug, Eq)]
pub struct Component<'a> {
    raw: &'a [u8],
    parsed: Prefix<'a>,
}
impl<'a> cmp::PartialEq for Component<'a> {
    fn eq(&self, other: &Component<'a>) -> bool {
        cmp::PartialEq::eq(&self.parsed, &other.parsed)
    }
}
impl<'a> cmp::PartialOrd for Component<'a> {
    fn partial_cmp(&self, other: &Component<'a>) -> Option<cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl<'a> cmp::Ord for Component<'a> {
    fn cmp(&self, other: &Component<'a>) -> cmp::Ordering {
        cmp::Ord::cmp(&self.parsed, &other.parsed)
    }
}
#[derive(Copy, Clone, Debug, PartialOrd, Ord, PartialEq, Eq)]
pub enum Small { A(u8), B(u16) }
fn main() {
    let a = Component { raw: b"C:", parsed: Prefix::Disk(b'C') };
    let b = Component { raw: b"\\\\?\\x", parsed: Prefix::Verbatim(b"x") };
    println!("{} {} {:?} {}", a == b, a == a, a.cmp(&b), a.raw.len() + b.raw.len());
    println!("{}", cmp::PartialEq::eq(&Small::A(1), &Small::B(1)));
    println!("{:?}", core::cmp::Ord::cmp(&Small::A(1), &Small::B(1)));
    println!("{:?}", std::cmp::PartialOrd::partial_cmp(&Small::B(2), &Small::B(1)));
    println!("{}", cmp::PartialEq::ne(&Prefix::Verbatim(b"x"), &Prefix::Disk(1)));
    println!("{:?}", cmp::Ord::max(Small::A(9), Small::B(0)));
}
