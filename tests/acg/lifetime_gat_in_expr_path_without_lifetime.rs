// A lifetime-only GAT in an expression path without its lifetime, inferred there: `<F as Form>::Multiplier::from(..)`
// of `type Multiplier<'a>` (crypto-bigint's modular pow)
use std::fmt::Debug;

#[derive(Debug, Clone)]
pub struct Params {
    pub base: u32,
}

#[derive(Debug, Clone)]
pub struct Mul<'a> {
    params: &'a Params,
    acc: u32,
}

impl<'a> From<&'a Params> for Mul<'a> {
    fn from(params: &'a Params) -> Self {
        Mul { params, acc: 1 }
    }
}

pub trait Multiplier<'a> {
    fn mul(&mut self, x: u32);
    fn get(&self) -> u32;
}

impl<'a> Multiplier<'a> for Mul<'a> {
    fn mul(&mut self, x: u32) {
        self.acc = self.acc * x % self.params.base;
    }
    fn get(&self) -> u32 {
        self.acc
    }
}

pub trait Form {
    type Multiplier<'a>: Debug + Clone + Multiplier<'a> + From<&'a Params>;
}

pub struct Monty;

impl Form for Monty {
    type Multiplier<'a> = Mul<'a>;
}

fn product<F: Form>(params: &Params, xs: &[u32]) -> u32 {
    let mut m = <F as Form>::Multiplier::from(params);
    for &x in xs {
        m.mul(x);
    }
    m.get()
}

fn main() {
    let p = Params { base: 1000 };
    println!("{}", product::<Monty>(&p, &[7, 11, 13, 17]));
    let m = <Monty as Form>::Multiplier::from(&p);
    println!("{:?}", m.clone().get());
}
