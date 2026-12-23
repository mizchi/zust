use std::ops::Neg;

#[derive(Clone, Copy)]
pub struct C<T> {
    pub re: T,
    pub im: T,
}

impl<T: Clone + Neg<Output = T>> C<T> {
    pub fn conj(&self) -> Self {
        C {
            re: self.re.clone(),
            im: -self.im.clone(),
        }
    }
}

impl<T: Fl> C<T> {
    pub fn finv(self) -> C<T> {
        self.conj()
    }
}

pub trait Extra {}
pub trait Fl: Copy + Neg<Output = Self> {}

pub trait CF: Copy + Neg<Output = Self> {
    fn conj(self) -> Self;
    fn recip(self) -> Self;
}

impl<T: Fl + Extra> CF for C<T> {
    fn conj(self) -> Self {
        self
    }
    fn recip(self) -> Self {
        self.finv()
    }
}

impl<T: Clone + Neg<Output = T>> Neg for C<T> {
    type Output = Self;
    fn neg(self) -> Self {
        C {
            re: -self.re,
            im: -self.im,
        }
    }
}

impl Fl for f64 {}

fn main() {
    let c = C {
        re: 1.0f64,
        im: 2.0,
    }
    .finv();
    println!("{} {}", c.re, c.im);
}
