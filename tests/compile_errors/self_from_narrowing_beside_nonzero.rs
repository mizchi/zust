// `Self::from(x)` in an impl for u8 with x: u64 is E0277 (no `From<u64> for u8`), also where the program names NonZero
use std::num::NonZero;
trait S { fn f(x: u64) -> Self; }
impl S for u8 { fn f(x: u64) -> Self { Self::from(x) } }
fn main() { let n = NonZero::new(3u8).unwrap(); println!("{} {}", <u8 as S>::f(300), n); }
