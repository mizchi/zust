// A generic const fn that fills an array building a static (jiff's `SmallStr<N>` abbreviations): through a type
// alias and with the const argument written, the static declared in a function and cloned in a match
#[derive(Clone, Debug, PartialEq)]
struct ArrayStr<const N: usize> { bytes: [u8; N], len: u8 }
#[derive(Clone, Debug, PartialEq)]
enum Kind<const N: usize> { Array(ArrayStr<N>), Static(&'static str), Heap(Box<str>) }
#[derive(Clone, Debug, PartialEq)]
pub struct SmallStr<const N: usize> { kind: Kind<N> }
impl<const N: usize> SmallStr<N> {
    pub const fn array(s: &str) -> SmallStr<N> {
        let mut bytes = [0u8; N];
        let b = s.as_bytes();
        let mut i = 0;
        while i < b.len() { bytes[i] = b[i]; i += 1; }
        SmallStr { kind: Kind::Array(ArrayStr { bytes, len: b.len() as u8 }) }
    }
}
const MAX: usize = 6;
pub type Abbreviation = SmallStr<MAX>;
struct Info { abbreviation: Abbreviation, n: u8 }
fn get(k: u8) -> Info {
    static UTC: Abbreviation = Abbreviation::array("UTC");
    static EST: Abbreviation = SmallStr::<6>::array("EST");
    match k {
        0 => Info { abbreviation: UTC.clone(), n: 0 },
        1 => Info { abbreviation: EST.clone(), n: 1 },
        _ => Info { abbreviation: SmallStr { kind: Kind::Static("X") }, n: 2 },
    }
}
fn main() {
    for k in 0..3 {
        let i = get(k);
        println!("{:?} {}", i.abbreviation, i.n);
    }
    println!("{}", get(0).abbreviation == get(0).abbreviation);
    let _ = Kind::<1>::Heap("h".into());
}
