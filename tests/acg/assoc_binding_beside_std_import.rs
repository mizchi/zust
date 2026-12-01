// An associated type's binding named like an item a `use` of std brings, `TryStream<Error = Error>` beside
// `use std::io::Error` (futures-util's into_async_read): the binding's name stays the trait's, its value io's
use std::io::Error;
trait TryStream { type Ok; type Error; fn get(&self) -> Result<Self::Ok, Self::Error>; }
struct S;
impl TryStream for S { type Ok = u8; type Error = Error; fn get(&self) -> Result<u8, Error> { Ok(3) } }
struct W<St>(St);
impl<St> W<St>
where
    St: TryStream<Error = Error>,
{
    fn go(&self) -> Result<St::Ok, Error> { self.0.get() }
}
fn f<T: TryStream<Ok = u8, Error = Error>>(t: T) -> u8 { t.get().unwrap_or(0) }
fn main() { println!("{:?} {}", W(S).go().map(|_| 1).ok(), f(S)); }
