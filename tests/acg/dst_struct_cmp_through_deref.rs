// An unsized struct reached through a reference beside one a `Deref` impl gives, compared (`*s.name() == *owned`):
// derive(PartialEq) of the struct, both sides the same place's pair (object's goff `*section.goff_name() == *section_name`)
use std::ops::Deref;

#[derive(PartialEq, Eq)]
#[repr(transparent)]
pub struct EStr([u8]);

impl EStr {
    pub const fn from_bytes(slice: &[u8]) -> &Self {
        unsafe { &*(slice as *const [u8] as *const Self) }
    }
}

pub struct EString(Vec<u8>);

impl Deref for EString {
    type Target = EStr;
    fn deref(&self) -> &EStr {
        EStr::from_bytes(&self.0)
    }
}

#[derive(Clone, Copy)]
pub struct EArray<const N: usize>([u8; N]);

impl<const N: usize> Deref for EArray<N> {
    type Target = EStr;
    fn deref(&self) -> &EStr {
        EStr::from_bytes(&self.0)
    }
}

struct Sec<'a> { name: &'a EStr }
impl<'a> Sec<'a> {
    fn name(&self) -> &'a EStr { self.name }
}

fn main() {
    let raw = [1u8, 2];
    let s = Sec { name: EStr::from_bytes(&raw) };
    let owned = EString(vec![1, 2]);
    let other = EString(vec![1]);
    const ONE: EArray<1> = EArray([1]);
    println!("{} {} {}", *s.name() == *owned, *s.name == *ONE, *ONE == *owned);
    println!("{} {} {}", *owned == *s.name(), *other == *ONE, *s.name() != *other);
}
