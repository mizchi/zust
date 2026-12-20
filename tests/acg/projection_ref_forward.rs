trait Seq {
    type Error;
}
trait Map {
    type Error;
}
impl<A: Seq> Seq for &mut A {
    type Error = A::Error;
}
impl<A: Map> Map for &mut A {
    type Error = A::Error;
}
struct W<T>(T);
impl<T> Seq for &mut W<T> {
    type Error = u8;
}
impl<T> Map for &mut W<T> {
    type Error = u8;
}
trait Visitor {
    fn seq<A: Seq>(self, x: A) -> Result<u32, A::Error>;
    fn map<A: Map>(self, x: A) -> Result<u32, A::Error>;
}
struct V;
impl Visitor for V {
    fn seq<A: Seq>(self, _: A) -> Result<u32, A::Error> {
        Ok(1)
    }
    fn map<A: Map>(self, _: A) -> Result<u32, A::Error> {
        Ok(2)
    }
}
trait De {
    type Error;
    fn read<V: Visitor>(self, v: V, yes: bool) -> Result<u32, Self::Error>;
}
impl<T> De for &mut W<T> {
    type Error = u8;
    fn read<V: Visitor>(self, v: V, yes: bool) -> Result<u32, Self::Error> {
        if yes { v.seq(self) } else { v.map(self) }
    }
}
fn main() {
    let mut w = W(42);
    println!("{:?} {:?}", w.read(V, true), w.read(V, false));
}
