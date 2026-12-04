// The associated type of an impl for a reference, beside another trait's forwarding impl for references that
// declares a type of the same name: serde's `impl<A: SeqAccess> SeqAccess for &mut A { type Error = A::Error; }`
// beside serde_json's `impl Serializer for &mut Serializer<W, F> { type Error = Error; }`
use std::fmt::Debug;

pub trait SeqAccess {
    type Error: Debug;
    fn next(&mut self) -> Result<Option<u8>, Self::Error>;
}
impl<'a, A: ?Sized + SeqAccess> SeqAccess for &'a mut A {
    type Error = A::Error;
    fn next(&mut self) -> Result<Option<u8>, Self::Error> {
        (**self).next()
    }
}
pub trait MapAccess {
    type Error: Debug;
    fn key(&mut self) -> Result<u8, Self::Error>;
}
impl<'a, A: ?Sized + MapAccess> MapAccess for &'a mut A {
    type Error = A::Error;
    fn key(&mut self) -> Result<u8, Self::Error> {
        (**self).key()
    }
}
pub trait Serializer: Sized {
    type Ok;
    type Error: Debug;
    fn put(self, v: u8) -> Result<Self::Ok, Self::Error>;
}
#[derive(Debug)]
pub struct Failed(u8);
pub struct Ser<W, F> {
    out: W,
    fmt: F,
}
pub struct Compact;
pub struct Pretty;
impl<'a, W: Extend<u8>, F> Serializer for &'a mut Ser<W, F> {
    type Ok = ();
    type Error = Failed;
    fn put(self, v: u8) -> Result<(), Failed> {
        if v == 0 {
            return Err(Failed(v));
        }
        self.out.extend([v]);
        Ok(())
    }
}
pub trait Serialize {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error>;
}
impl Serialize for u8 {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.put(*self)
    }
}
fn to_vec<T: Serialize, F>(v: &T, fmt: F) -> Result<Vec<u8>, <&'static mut Ser<Vec<u8>, F> as Serializer>::Error>
where
    F: 'static,
{
    let mut ser = Ser { out: Vec::new(), fmt };
    let r: Result<(), Failed> = v.serialize(&mut ser);
    r?;
    Ok(ser.out)
}
struct Count(u8);
impl SeqAccess for Count {
    type Error = String;
    fn next(&mut self) -> Result<Option<u8>, String> {
        if self.0 == 0 {
            return Ok(None);
        }
        self.0 -= 1;
        Ok(Some(self.0))
    }
}
fn drain<A: SeqAccess>(mut a: A) -> Result<Vec<u8>, A::Error> {
    let mut v = vec![];
    while let Some(x) = a.next()? {
        v.push(x);
    }
    Ok(v)
}
fn main() {
    println!("{:?}", to_vec(&7u8, Compact));
    println!("{:?}", to_vec(&0u8, Pretty));
    let mut c = Count(3);
    println!("{:?}", drain(&mut c));
    println!("{:?}", drain(c));
}
