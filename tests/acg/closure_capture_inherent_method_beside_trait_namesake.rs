pub trait Flags {
    fn bits(&self) -> u32;
    fn contains(&self, other: Self) -> bool
    where
        Self: Sized,
    {
        self.bits() & other.bits() == other.bits()
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct D(u32);
impl D {
    pub const DEBUG: D = D(1);
    pub const COPY: D = D(2);
    pub const EQ: D = D(4);
    pub const fn contains(&self, o: D) -> bool {
        self.0 & o.0 == o.0
    }
}
impl Flags for D {
    fn bits(&self) -> u32 {
        self.0
    }
}
impl From<D> for Vec<&'static str> {
    fn from(derivable_traits: D) -> Vec<&'static str> {
        [(D::DEBUG, "Debug"), (D::COPY, "Copy"), (D::EQ, "Eq")]
            .iter()
            .filter_map(|&(flag, derive)| derivable_traits.contains(flag).then_some(derive))
            .collect()
    }
}
fn main() {
    let v: Vec<&'static str> = D(5).into();
    println!("{:?} {}", v, Flags::contains(&D(3), D(1)));
}
