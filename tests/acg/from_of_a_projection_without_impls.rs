//! `Alias::<C>::from(x)` with `type Point: From<Self::Affine>`, of a trait that nothing in the program implements, as in
//! elliptic-curve alone: x is of the bound's type, not a Self, beside other impls of `From`

pub trait Group {
    fn is_identity(&self) -> bool;
}

pub trait Arith {
    type Affine: Copy;
    type Point: From<Self::Affine> + Group;
}

pub type Point<C> = <C as Arith>::Point;

pub fn at_infinity<C: Arith>(point: C::Affine) -> bool {
    Point::<C>::from(point).is_identity()
}

pub fn at_infinity_projection<C: Arith>(point: C::Affine) -> bool {
    <<C as Arith>::Point>::from(point).is_identity()
}

#[derive(Clone, Copy)]
struct Affine(u8);
#[derive(Clone, Copy)]
struct Projective(u8);

impl From<Projective> for Affine {
    fn from(point: Projective) -> Affine {
        Affine(point.0 + 1)
    }
}

fn main() {
    println!("{}", Affine::from(Projective(6)).0);
}
