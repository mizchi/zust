// The fns of traits through the path of a type: `(u16, u8)::mk` by its own impl, a type of a module (`m::S::mk`), an
// alias, a provided fn and the fn of an impl for any type, each called and as a value
trait Mk {
    fn mk() -> u32;
    fn sh(&self) -> u32;
    fn provided() -> u32 {
        Self::mk() * 10
    }
}

impl Mk for (u8, u8) {
    fn mk() -> u32 { 1 }
    fn sh(&self) -> u32 { 11 }
}

impl Mk for (u16, u8) {
    fn mk() -> u32 { 2 }
    fn sh(&self) -> u32 { 12 }
}

impl Mk for [u8; 2] {
    fn mk() -> u32 { 3 }
    fn sh(&self) -> u32 { 13 }
}

impl Mk for [u16; 2] {
    fn mk() -> u32 { 4 }
    fn sh(&self) -> u32 { 14 }
}

impl Mk for [u16] {
    fn mk() -> u32 { 5 }
    fn sh(&self) -> u32 { 15 }
}

type Pair = (u16, u8);

mod m {
    pub struct S;
    pub struct G<T>(pub T);
    pub type Alias = S;
    pub mod inner {
        pub fn all() -> [u32; 3] {
            use crate::Mk;
            [super::S::provided(), crate::m::G::<u8>::provided(), super::Alias::mk()]
        }
    }
}

impl Mk for m::S {
    fn mk() -> u32 { 6 }
    fn sh(&self) -> u32 { 16 }
}

impl Mk for m::G<u8> {
    fn mk() -> u32 { 7 }
    fn sh(&self) -> u32 { 17 }
}

trait Any {
    fn size() -> usize;
    fn twice(&self) -> usize {
        Self::size() * 2
    }
    fn name() -> &'static str {
        "any"
    }
}

impl<T> Any for T {
    fn size() -> usize {
        std::mem::size_of::<T>()
    }
}

fn main() {
    println!("{} {} {}", <(u8, u8)>::mk(), <(u16, u8)>::mk(), Pair::mk());
    println!("{} {} {}", <[u8; 2]>::mk(), <[u16; 2]>::mk(), <[u16]>::mk());
    println!("{} {} {}", <(u8, u8)>::provided(), Pair::provided(), <[u16]>::provided());
    println!("{} {}", Pair::sh(&(1, 2)), <[u16; 2]>::sh(&[1, 2]));
    let fns: [fn() -> u32; 4] = [<(u8, u8)>::mk, <(u16, u8)>::mk, Pair::mk, <[u16; 2]>::provided];
    println!("{:?}", fns.iter().map(|f| f()).collect::<Vec<_>>());
    println!("{:?}", [(1u16, 2u8)].iter().map(Pair::sh).collect::<Vec<_>>());

    println!("{} {} {}", m::S::mk(), m::S::provided(), m::Alias::provided());
    println!("{} {} {}", m::G::<u8>::provided(), m::S::sh(&m::S), m::G::sh(&m::G(1u8)));
    println!("{:?}", m::inner::all());
    let f = m::S::provided;
    println!("{} {}", f(), None.unwrap_or_else(m::G::<u8>::provided));

    println!("{} {} {}", u16::size(), m::S::size(), <Vec<u8>>::size());
    let f = u32::size;
    let g: fn() -> usize = m::G::<u64>::size;
    let h = || <&str>::size();
    println!("{} {} {}", f(), g(), h());
    println!("{} {} {}", m::S::name(), None.unwrap_or_else(u8::size), None.unwrap_or_else(m::S::name));
    println!("{:?}", [1u8, 2].iter().map(u8::twice).collect::<Vec<_>>());
}
