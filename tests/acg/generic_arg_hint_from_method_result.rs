// A generic method call that is an argument, `u32::deserialize(7u32.into_de())`: its open parameter (the error
// type of `IntoDe<E>`) is what the inference found for the call (serde's value deserializers).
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
struct Other(usize);
impl Error for Other {
    fn custom(msg: &str) -> Self {
        Other(msg.len())
    }
}
trait Deserializer {
    type Error: Error;
    fn get_u32(self) -> Result<u32, Self::Error>;
}
struct U32De<E>(u32, PhantomData<E>);
impl<E: Error> Deserializer for U32De<E> {
    type Error = E;
    fn get_u32(self) -> Result<u32, E> {
        if self.0 > 255 {
            Err(E::custom("too big"))
        } else {
            Ok(self.0)
        }
    }
}
trait IntoDe<E: Error> {
    type De: Deserializer<Error = E>;
    fn into_de(self) -> Self::De;
}
impl<E: Error> IntoDe<E> for u32 {
    type De = U32De<E>;
    fn into_de(self) -> U32De<E> {
        U32De(self, PhantomData)
    }
}
trait Deserialize: Sized {
    fn deserialize<D: Deserializer>(d: D) -> Result<Self, D::Error>;
}
impl Deserialize for u32 {
    fn deserialize<D: Deserializer>(d: D) -> Result<u32, D::Error> {
        d.get_u32()
    }
}
impl Deserialize for u8 {
    fn deserialize<D: Deserializer>(d: D) -> Result<u8, D::Error> {
        d.get_u32().map(|v| v as u8)
    }
}
fn run() -> Result<u32, Other> {
    let a = u32::deserialize(300u32.into_de())?;
    Ok(a)
}
fn main() {
    let n: Result<u32, ValueError> = u32::deserialize(7u32.into_de());
    println!("{:?}", n);
    let w: Result<u8, ValueError> = u8::deserialize(300u32.into_de());
    println!("{:?}", w);
    let o: Result<u32, Other> = Deserialize::deserialize(300u32.into_de());
    println!("{:?} {:?}", o, run());
}
