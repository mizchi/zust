// serde's from_str shape: the value deserialized through `T::deserialize(&mut de)` borrows from the input ('de), so
// the input cannot be dropped while it is used (the case that compiles is tests/acg/serde_shapes.rs)
trait Read<'de> { fn next(&mut self) -> Option<&'de str>; }
struct StrRead<'a> { s: Option<&'a str> }
impl<'a> Read<'a> for StrRead<'a> { fn next(&mut self) -> Option<&'a str> { self.s.take() } }

trait Deserializer<'de> { type Error; fn take(self) -> Result<&'de str, Self::Error>; }
trait Deserialize<'de>: Sized { fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error>; }

struct De<R> { r: R }
impl<R> De<R> { fn end(&mut self) -> Result<(), String> { Ok(()) } }
impl<'de, 'a, R: Read<'de>> Deserializer<'de> for &'a mut De<R> {
    type Error = String;
    fn take(self) -> Result<&'de str, String> { self.r.next().ok_or_else(|| "eof".to_string()) }
}

#[derive(Debug)]
struct W<'a> { s: &'a str }
impl<'de: 'a, 'a> Deserialize<'de> for W<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> { Ok(W { s: d.take()? }) }
}

fn from_trait<'de, R: Read<'de>, T: Deserialize<'de>>(read: R) -> Result<T, String> {
    let mut de = De { r: read };
    let value = T::deserialize(&mut de)?;
    de.end()?;
    Ok(value)
}

fn from_str<'a, T: Deserialize<'a>>(s: &'a str) -> Result<T, String> { from_trait(StrRead { s: Some(s) }) }

fn main() {
    let raw = String::from("hello");
    let w: W = from_str(&raw).unwrap();
    drop(raw);
    println!("{w:?}");
}
