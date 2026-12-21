use std::ops::Neg;

#[derive(Clone, Copy)]
struct C<T> {
    re: T,
    im: T,
}

impl<T: Clone + Neg<Output = T>> C<T> {
    fn conj(&self) -> Self {
        C {
            re: self.re.clone(),
            im: -self.im.clone(),
        }
    }
}

impl<T: Copy + Neg<Output = T>> C<T> {
    fn finv(self) -> C<T> {
        self.conj()
    }
}

trait Extra {}

impl Extra for f64 {}

trait CF {
    fn conj(self) -> Self;
    fn recip(self) -> Self;
}

impl<T: Copy + Neg<Output = T> + Extra> CF for C<T> {
    fn conj(self) -> Self {
        self
    }
    fn recip(self) -> Self {
        self.finv()
    }
}

fn bounded<T: Copy + Neg<Output = T> + Extra>(x: C<T>) -> C<T> {
    x.conj()
}
fn main() {
    let v = bounded(C {
        re: 5.0f64,
        im: 6.0,
    });
    println!("{} {}", v.re, v.im);
    let w = C {
        re: 7.0f32,
        im: 8.0,
    }
    .conj();
    println!("{} {}", w.re, w.im);
    let c = C {
        re: 1.0f64,
        im: 2.0,
    }
    .finv();
    let d = CF::recip(C {
        re: 3.0f64,
        im: 4.0,
    });
    println!("{} {} {} {}", c.re, c.im, d.re, d.im);
}
