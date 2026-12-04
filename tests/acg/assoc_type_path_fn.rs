trait Sel {
    type Plain: Default;
}
struct A;
#[derive(Default, Debug)]
struct B(u8);
impl B {
    fn make(n: u8) -> B {
        B(n)
    }
}
impl Sel for A {
    type Plain = B;
}
fn g<S: Sel>() -> S::Plain {
    <S as Sel>::Plain::default()
}
fn main() {
    let r = <A as Sel>::Plain::default();
    println!("{:?}", r);
    let m = <A as Sel>::Plain::make(3);
    println!("{:?} {:?}", m, g::<A>());
}
