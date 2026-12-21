struct Info<'a>(&'a u8);
type Callback = Box<dyn Fn(&[u8], &mut [u8], &Info) + Send + Sync>;
fn make(a: &Info, _x: u8) -> Result<Callback, ()> {
    let x = *a.0;
    Ok(Box::new(move |_: &[u8], _: &mut [u8], v: &Info| {
        println!("{}", *v.0 + x)
    }))
}
struct S {
    v: u8,
    f: Option<Callback>,
    inf: Info<'static>,
}
impl S {
    fn info(&self) -> &Info<'static> {
        &self.inf
    }
    fn go(&mut self, out: &mut [u8]) -> Result<(), ()> {
        let f = {
            if self.f.is_none() {
                self.f = Some(make(self.info(), self.v)?);
            }
            self.f.as_deref().unwrap()
        };
        f(&[1], out, self.info());
        self.v = 2;
        Ok(())
    }
}
fn main() {
    let mut s = S {
        v: 3,
        f: None,
        inf: Info(&3),
    };
    s.go(&mut [1]).unwrap();
}
