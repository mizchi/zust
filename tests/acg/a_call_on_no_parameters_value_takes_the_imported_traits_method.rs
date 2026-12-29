//! A method call on a value that is no type parameter's, of the type that the parameter has in the instance, is not the
//! bound's: here of the trait that the module imports, where the parameter is bounded by another with the method
mod a {
    pub trait A {
        fn go(&self) -> u8;
    }
}
mod b {
    pub trait B {
        fn go(&self) -> &'static str;
    }
}
struct S;
impl a::A for S {
    fn go(&self) -> u8 {
        1
    }
}
impl b::B for S {
    fn go(&self) -> &'static str {
        "b"
    }
}
mod m {
    use super::b::B;
    pub fn f<T: super::a::A>(xs: &[T], ys: Vec<super::S>) {
        for x in xs {
            print!("{} ", x.go() + 1);
        }
        for y in &ys {
            print!("{} ", y.go().len());
        }
        ys.iter().for_each(|y| print!("{} ", y.go()));
        println!();
    }
}
fn main() {
    m::f(&[S], vec![S, S]);
}
