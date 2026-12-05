// An impl with a parameter only its where clause says, `impl<I, T, E> De for SeqDe<I, E> where I: Iterator<Item =
// T>`: its associated type (`D::Error`) is known where it does not name that parameter (serde's `SeqDeserializer`).
// And a trait method of an impl for a reference on a literal, `"x".into_de()`.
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
trait Deserializer<'de>: Sized {
    type Error: Error;
    fn get_str(self) -> Result<String, Self::Error>;
}
trait IntoDe<'de, E: Error = ValueError> {
    type De: Deserializer<'de, Error = E>;
    fn into_de(self) -> Self::De;
}
struct StrDe<'a, E>(&'a str, PhantomData<E>);
impl<'de, 'a, E: Error> Deserializer<'de> for StrDe<'a, E> {
    type Error = E;
    fn get_str(self) -> Result<String, E> {
        if self.0.is_empty() {
            Err(E::custom("empty"))
        } else {
            Ok(self.0.to_string())
        }
    }
}
impl<'de, 'a, E: Error> IntoDe<'de, E> for &'a str {
    type De = StrDe<'a, E>;
    fn into_de(self) -> StrDe<'a, E> {
        StrDe(self, PhantomData)
    }
}
struct SeqDe<I, E> {
    iter: std::iter::Fuse<I>,
    count: usize,
    marker: PhantomData<E>,
}
impl<I, E> SeqDe<I, E>
where
    I: Iterator,
{
    fn new(iter: I) -> Self {
        SeqDe { iter: iter.fuse(), count: 0, marker: PhantomData }
    }
}
impl<'de, I, T, E> Deserializer<'de> for SeqDe<I, E>
where
    I: Iterator<Item = T>,
    T: IntoDe<'de, E>,
    E: Error,
{
    type Error = E;
    fn get_str(mut self) -> Result<String, E> {
        match self.iter.next() {
            Some(x) => {
                self.count += 1;
                x.into_de().get_str()
            }
            None => Err(E::custom("no items")),
        }
    }
}
trait Deserialize<'de>: Sized {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>;
}
impl<'de> Deserialize<'de> for String {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.get_str()
    }
}
impl<'de, T> Deserialize<'de> for Vec<T>
where
    T: Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = deserializer.get_str()?;
        Ok(Vec::with_capacity(s.len()))
    }
}
fn main() {
    let a: Result<String, ValueError> = String::deserialize("x".into_de());
    println!("{:?}", a);
    let v: Result<Vec<String>, ValueError> = Vec::deserialize(SeqDe::new(vec!["a", "b"].into_iter()));
    println!("{:?}", v.map(|v| v.capacity() >= 1));
    let e: Result<String, ValueError> = String::deserialize(SeqDe::new(Vec::<&str>::new().into_iter()));
    println!("{:?}", e);
}
