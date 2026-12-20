use std::ops::Div;

struct Big(String);

impl Div for Big {
    type Output = Big;
    fn div(self, rhs: Big) -> Big {
        Big(format!("{}/{}", self.0, rhs.0))
    }
}

fn replace_with<T: Default>(x: &mut T, f: impl FnOnce(T) -> T) {
    let y = std::mem::replace(x, T::default());
    *x = f(y);
}

fn reduce<T: Default + Div<Output = T>>(numer: &mut T, g: T) {
    replace_with(numer, |x| x / g);
}

impl Default for Big {
    fn default() -> Big {
        Big(String::new())
    }
}

fn main() {
    let mut n = 12u32;
    reduce(&mut n, 4);
    let mut b = Big(String::from("12"));
    reduce(&mut b, Big(String::from("4")));
    println!("{} {}", n, b.0);
}
