// An enum variant passed where the parameter's type is open in part, `T::try_from(v).or(Err(E::Overflow))?` of `fn
// or<F>(self, res: Result<T, F>)`: the receiver's T is the variant's, which its fields do not give, and F is the
// field's (image's pnm decoder, in a generic fn instantiated with u8 and u16)
#[derive(Debug)]
enum E { Overflow, Empty }
fn conv<T: TryFrom<u32>>(v: u32) -> Result<T, E> {
    Ok(T::try_from(v).or(Err(E::Overflow))?)
}
fn first<T: Copy>(xs: &[T]) -> Result<T, E> {
    let x = xs.first().copied().ok_or(E::Empty).or(Err(E::Overflow))?;
    Ok(x)
}
fn pick(a: Option<u8>) -> u8 {
    a.or(Some(7)).map(|x| x + 1).unwrap_or(0)
}
fn main() {
    println!("{:?} {:?} {:?}", conv::<u8>(300), conv::<u16>(300), conv::<u8>(30));
    println!("{:?} {:?} {} {}", first(&[4u8]), first::<u16>(&[]), pick(None), pick(Some(1)));
}
