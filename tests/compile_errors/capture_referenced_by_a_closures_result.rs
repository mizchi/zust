// The closure's result is a reference to the capture.
struct Object<'a> {
    d: &'a [u8],
}
impl<'a> Object<'a> {
    fn section(&self, n: usize) -> Option<&'a [u8]> {
        self.d.get(n..)
    }
}
struct Pk<R> {
    a: R,
}
impl<T> Pk<T> {
    fn load<F, E>(mut f: F) -> std::result::Result<Self, E>
    where
        F: FnMut(Option<usize>) -> std::result::Result<T, E>,
    {
        Ok(Pk { a: f(Some(1))? })
    }
}
fn new<'d>(d: Option<Object<'d>>) -> Option<Pk<&'d Object<'d>>> {
    let mut p = None;
    if let Some(dwp) = d {
        p = Some(Pk::load(|id| -> Result<_, u8> { Ok(id.map(|_| &dwp).unwrap()) }).ok()?);
    }
    p
}
fn main() {
    println!("{:?}", new(Some(Object { d: &[1, 2] })).unwrap().a.section(1));
}
