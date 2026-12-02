// A module that only re-exports variants, named like a std module (`mod fmt { pub use crate::E::*; }`): its `fmt::X`
// is E's. A program's enum of unit variants named like std's (`Bound`): its variants stay values. A trait's `unsafe`
// method through `<T as Tr>::m` of an object T, in an `unsafe` block.
#[derive(Debug, PartialEq)]
pub enum E {
    X,
    A,
}
mod fmt {
    pub use crate::E::*;
}
mod io {
    pub use crate::E::*;
}
const N: isize = io::A as isize;

#[derive(Debug, Clone, Copy)]
enum Bound {
    Included,
    Excluded,
}

trait Danger {
    unsafe fn act(&self) -> u32;
}
impl Danger for u32 {
    unsafe fn act(&self) -> u32 {
        *self
    }
}
fn call<T: ?Sized + Danger>(x: &T) -> u32 {
    unsafe { <T as Danger>::act(x) }
}

fn main() {
    let x = fmt::X;
    println!("{:?} {}", x, N);
    match x {
        fmt::X => println!("x"),
        _ => {}
    }
    let b = Some(Bound::Included);
    let c = Bound::Excluded;
    println!("{:?} {:?}", b, c);
    let d: &dyn Danger = &3u32;
    println!("{}", call(d));
}
