use std::ops::Mul;

pub trait Field: Sized + for<'a> Mul<&'a Self, Output = Self> {
    fn invert(&self) -> Self;
}

#[allow(dead_code)]
pub fn ratio<F: Field>(num: &F, div: &F) -> F {
    <F as Field>::invert(div) * num
}

#[derive(Debug)]
struct G(u64);

impl<'a> Mul<&'a G> for G {
    type Output = G;
    fn mul(self, o: &G) -> G {
        G(self.0 * o.0 % 7)
    }
}

impl Field for G {
    fn invert(&self) -> G {
        G((1..7).find(|x| x * self.0 % 7 == 1).unwrap())
    }
}

fn main() {
    println!("{:?}", ratio(&G(3), &G(2)));
}
