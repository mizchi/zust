struct Ctxt;
impl Ctxt {
    fn check(self) -> Result<(), ()> {
        Ok(())
    }
}
struct Source<'a>(&'a str);
struct Out<'a>(&'a str);
trait Convert: Sized {
    type Input;
    fn convert(c: &Ctxt, arg: Self::Input) -> Self;
}
impl<'a> Convert for Out<'a> {
    type Input = Source<'a>;
    fn convert(_: &Ctxt, arg: Source<'a>) -> Self {
        Out(arg.0)
    }
}
impl<'a> Out<'a> {
    fn parse(s: &'a str) -> Result<Out<'a>, ()> {
        let ctxt = Ctxt;
        let result = Some(Source(s))
            .ok_or(())
            .map(|src| Self::convert(&ctxt, src));
        ctxt.check().map(|()| result.expect("failed"))
    }
}
fn main() {
    println!("{}", Out::parse("abc").unwrap().0);
}
