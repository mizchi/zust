// #504 review, round 3: a named trait's `into` for a Vec is its own; a char's failed try_into is TryFromCharError
use std::char::TryFromCharError;
use std::convert::Infallible;
trait Scramble {
    fn into(self) -> Box<[u8]>;
}
impl Scramble for Vec<u8> {
    fn into(self) -> Box<[u8]> { vec![9].into_boxed_slice() }
}
fn main() {
    let b: Box<[u8]> = Scramble::into(vec![1u8, 2]);
    let c: Box<[u8]> = Into::into(vec![1u8, 2]);
    println!("{:?} {:?}", b, c);
    let r: Result<u8, _> = '日'.try_into();
    println!("{} {:?}", r.unwrap_err(), r);
    let k: Result<u16, TryFromCharError> = 'a'.try_into();
    let w: Result<u8, TryFromCharError> = u8::try_from('é');
    println!("{:?} {:?}", k, w);
    let wide: Result<u32, _> = '日'.try_into();
    let wide: Result<u32, Infallible> = wide;
    let wider: Result<u64, Infallible> = '日'.try_into();
    let widest: Result<u128, Infallible> = '日'.try_into();
    println!("{:?} {:?} {:?}", wide, wider, widest);
}
