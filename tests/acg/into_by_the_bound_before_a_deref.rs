// `x.into()` of a value whose type has a bound `T: Into<U>`, where no struct is expected (`&x.into()` passed as a
// `&[u8]`): into U, then deref-coerced, as rustc does (tonic's `str::from_utf8(&s.into())` of `s: impl Into<Bytes>`
// given a Bytes), not a method of what the value derefs to
struct Bytes(Vec<u8>);
impl std::ops::Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] { &self.0 }
}
impl From<String> for Bytes {
    fn from(s: String) -> Bytes { Bytes(s.into_bytes()) }
}
impl From<&'static str> for Bytes {
    fn from(s: &'static str) -> Bytes { Bytes(s.as_bytes().to_vec()) }
}
fn from_shared(s: impl Into<Bytes>) -> Result<String, std::str::Utf8Error> {
    let s = std::str::from_utf8(&s.into())?.to_string();
    Ok(s)
}
fn generic<B: Into<Bytes>>(b: B) -> usize {
    let n = <[u8]>::len(&b.into());
    n
}
fn main() {
    println!("{:?}", from_shared("https://example.com".to_string()));
    println!("{:?}", from_shared("x"));
    println!("{}", generic("abc"));
    println!("{:?}", from_shared(Bytes(vec![b'q'])));
    println!("{}", generic(Bytes(vec![1, 2])));
}
