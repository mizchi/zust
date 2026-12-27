// The closure's result keeps a boxed closure that borrows the capture.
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
struct H<'a> {
    f: Box<dyn Fn(usize) -> Option<&'a [u8]> + 'a>,
}
fn new<'d>(d: Option<Object<'d>>) -> Option<Pk<H<'d>>> {
    let mut p = None;
    if let Some(dwp) = d {
        p = Some(
            Pk::load(|_| -> Result<H<'d>, u8> {
                Ok(H {
                    f: Box::new(|k| dwp.section(k)),
                })
            })
            .ok()?,
        );
    }
    p
}
fn main() {
    println!("{:?}", (new(Some(Object { d: &[1, 2] })).unwrap().a.f)(1));
}
