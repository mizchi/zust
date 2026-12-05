// The hint of a generic method call that is an argument, where its receiver is a generic call of its own
// (`de(make(7u32).into_de())`), and inside another generic call.
use std::marker::PhantomData;
trait Error: Sized + std::fmt::Debug {
    fn custom(msg: &str) -> Self;
}
#[derive(Debug)]
struct ValueError(String);
impl Error for ValueError {
    fn custom(msg: &str) -> Self {
        ValueError(msg.to_string())
    }
}
#[derive(Debug)]
struct Other(u32);
impl Error for Other {
    fn custom(_: &str) -> Self {
        Other(0)
    }
}
trait Deserializer: Sized {
    type Error: Error;
    fn get_u32(self) -> Result<u32, Self::Error>;
}
trait IntoDe<E: Error = ValueError> {
    type De: Deserializer<Error = E>;
    fn into_de(self) -> Self::De;
}
struct U32De<E>(u32, PhantomData<E>);
impl<E: Error> Deserializer for U32De<E> {
    type Error = E;
    fn get_u32(self) -> Result<u32, E> {
        if self.0 > 100 { Err(E::custom("too big")) } else { Ok(self.0) }
    }
}
impl<E: Error> IntoDe<E> for u32 {
    type De = U32De<E>;
    fn into_de(self) -> U32De<E> {
        U32De(self, PhantomData)
    }
}
fn make<T: Copy>(x: T) -> T {
    x
}
fn wrap<T>(x: T) -> Option<T> {
    Some(x)
}
fn de<D: Deserializer>(d: D) -> Result<u32, D::Error> {
    d.get_u32()
}
fn main() {
    // the receiver is a generic call of its own
    let a: Result<u32, ValueError> = de(make(7u32).into_de());
    let b: Result<u32, Other> = de(make(700u32).into_de());
    // a generic call around the method call
    let c: Option<Result<u32, Other>> = wrap(de(make(5u32).into_de()));
    println!("{:?} {:?} {:?}", a, b, c);
}
