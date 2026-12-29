#![allow(unused)]
trait Name {
    fn name(&self) -> u8;
}
struct Param(u8);
impl Name for Param {
    fn name(&self) -> u8 {
        self.0
    }
}
impl<T: ?Sized + Name> Name for &T {
    fn name(&self) -> u8 {
        42
    }
}
struct Wrapper<T>(T);
fn make<T>(t: T) -> Result<Wrapper<impl FnMut()>, ()> {
    Ok(Wrapper(move || {
        let _ = &t;
    }))
}
fn main() {
    let values = vec![Param(7), Param(9)];
    let mut sum = 0;
    for param in values.iter().filter(|p| p.0 > 0) {
        let found = [7, 9].iter().any(|n| *n == param.name());
        sum += found as u8;
    }
    println!("{}", sum);
}
