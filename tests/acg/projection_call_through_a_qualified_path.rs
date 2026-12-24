// `<T as UWith>::MontyForm::one(&p)`: a fn of an associated type through a qualified path, whose result's operators
// are the associated type's; and `a + b` of the left's own type beside a bound with another right side
use std::ops::Add;

pub trait Monty: Clone + Add<Output = Self> + for<'a> Add<&'a Self, Output = Self> {
    fn one(p: &u64) -> Self;
    fn get(&self) -> u64;
}

pub trait UWith {
    type MontyForm: Monty;
}

#[derive(Clone, Debug)]
pub struct M(u64);

impl Add for M {
    type Output = M;
    fn add(self, o: M) -> M {
        M(self.0 + o.0)
    }
}

impl<'a> Add<&'a M> for M {
    type Output = M;
    fn add(self, o: &M) -> M {
        M(self.0 * 10 + o.0)
    }
}

impl Monty for M {
    fn one(p: &u64) -> M {
        M(*p)
    }
    fn get(&self) -> u64 {
        self.0
    }
}

impl UWith for u64 {
    type MontyForm = M;
}

fn lucas<T: UWith>(p: u64) -> u64 {
    let one = <T as UWith>::MontyForm::one(&p);
    let two = one.clone() + &one;
    let three = two.clone() + one;
    three.get()
}

fn by_value<X: Clone + Add<Output = X> + for<'a> Add<&'a X, Output = X>>(a: X) -> X {
    a.clone() + a
}

fn by_ref<X: Clone + Add<Output = X> + for<'a> Add<&'a X, Output = X>>(a: X) -> X {
    a.clone() + &a
}

fn main() {
    let concrete = <u64 as UWith>::MontyForm::one(&2);
    let sum = concrete.clone() + &concrete;
    println!("{} {}", lucas::<u64>(1), sum.get());
    println!("{:?} {:?}", by_value(M(3)), by_ref(M(3)));
}
