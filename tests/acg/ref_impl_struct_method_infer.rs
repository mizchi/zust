use std::marker::PhantomData;
#[derive(Debug)]
struct Error;
trait Visitor<'de>: Sized {
    type Value;
    fn visit(self, n: usize) -> Result<Self::Value, Error>;
}
trait Deserializer<'de>: Sized {
    type Error;
    fn seq_short<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Self::Error>;
    fn seq_qual<V>(self, v: V) -> Result<<V as Visitor<'de>>::Value, <Self as Deserializer<'de>>::Error>
    where
        V: Visitor<'de>;
}
struct De<'de>(&'de str);
impl<'de, 'a> Deserializer<'de> for &'a mut De<'de> {
    type Error = Error;
    fn seq_short<V: Visitor<'de>>(self, v: V) -> Result<V::Value, Error> {
        v.visit(self.0.len())
    }
    fn seq_qual<V>(self, v: V) -> Result<<V as Visitor<'de>>::Value, <Self as Deserializer<'de>>::Error>
    where
        V: Visitor<'de>,
    {
        v.visit(self.0.len() + 1)
    }
}
trait Peek: Sized {
    fn peek<'v, V: Visitor<'v>>(self, v: V) -> Result<V::Value, Error>;
}
impl<'a, 'de> Peek for &'a De<'de> {
    fn peek<'v, V: Visitor<'v>>(self, v: V) -> Result<V::Value, Error> {
        v.visit(self.0.len() + 2)
    }
}
struct VecVisitor<T> {
    marker: PhantomData<T>,
}
impl<'de, T: Default> Visitor<'de> for VecVisitor<T> {
    type Value = Vec<T>;
    fn visit(self, n: usize) -> Result<Vec<T>, Error> {
        Ok((0..n).map(|_| T::default()).collect())
    }
}
fn short<'de, T: Default, D: Deserializer<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    let visitor = VecVisitor { marker: PhantomData };
    d.seq_short(visitor)
}
fn qual<'de, T: Default, D: Deserializer<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    let visitor = VecVisitor { marker: PhantomData };
    d.seq_qual(visitor)
}
fn main() {
    let mut de = De("ab");
    let a: Result<Vec<bool>, Error> = short(&mut de);
    let b: Result<Vec<u8>, Error> = qual(&mut de);
    println!("{:?} {:?}", a, b);
    // the call takes the reference (`&mut de`), and the visitor's parameter comes from what the result is used as
    let c = de.seq_short(VecVisitor { marker: PhantomData });
    let c: Result<Vec<u16>, Error> = c;
    let r = &mut de;
    let d: Result<Vec<i8>, Error> = r.seq_qual(VecVisitor { marker: PhantomData });
    println!("{:?} {:?}", c, d);
    // an impl for `&De`: from the value, from `&De`, and from `&mut De` (reborrowed as shared)
    let e: Result<Vec<char>, Error> = de.peek(VecVisitor { marker: PhantomData });
    let f = (&de).peek(VecVisitor { marker: PhantomData });
    let g = (&mut de).peek(VecVisitor { marker: PhantomData }).map(|v: Vec<String>| v.len());
    let f: Vec<Option<u8>> = f.unwrap();
    println!("{:?} {:?} {:?}", e, f, g);
}
