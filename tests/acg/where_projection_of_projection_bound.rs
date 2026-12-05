// A where clause on a projection of a parameter's associated type, `<I::Item as Pair>::First: IntoDe<E>`: the
// bound's trait arguments say the caller's `E` (serde's `MapDeserializer`).
use std::marker::PhantomData;
trait IntoDe<E> {
    type D: Name;
    fn into_de(self) -> Self::D;
}
trait Name {
    fn name(&self) -> String;
}
struct StrDe<E>(String, PhantomData<E>);
impl<E: Tag> Name for StrDe<E> {
    fn name(&self) -> String {
        format!("{}:{}", self.0, E::tag())
    }
}
trait Tag {
    fn tag() -> &'static str;
}
struct A;
struct B;
impl Tag for A {
    fn tag() -> &'static str {
        "A"
    }
}
impl Tag for B {
    fn tag() -> &'static str {
        "B"
    }
}
impl<E: Tag> IntoDe<E> for String {
    type D = StrDe<E>;
    fn into_de(self) -> StrDe<E> {
        StrDe(self, PhantomData)
    }
}
trait Pair {
    type First;
    fn first(self) -> Self::First;
}
impl<X, Y> Pair for (X, Y) {
    type First = X;
    fn first(self) -> X {
        self.0
    }
}
struct MapDe<I, E>(I, PhantomData<E>);
impl<I, E> MapDe<I, E>
where
    I: Iterator,
    I::Item: Pair,
    <I::Item as Pair>::First: IntoDe<E>,
{
    fn next_key(&mut self) -> Option<String> {
        let kv = self.0.next()?;
        let k = kv.first();
        let de = k.into_de();
        Some(de.name())
    }
}
fn direct<T: IntoDe<E>, E>(t: T) -> String {
    t.into_de().name()
}
fn main() {
    let v = vec![("k".to_string(), 1u8), ("l".to_string(), 2)];
    let mut m: MapDe<_, A> = MapDe(v.clone().into_iter(), PhantomData);
    println!("{:?} {:?} {:?}", m.next_key(), m.next_key(), m.next_key());
    let mut n: MapDe<_, B> = MapDe(v.into_iter(), PhantomData);
    println!("{:?}", n.next_key());
    println!("{} {}", direct::<String, A>("d".to_string()), direct::<_, B>("e".to_string()));
}
