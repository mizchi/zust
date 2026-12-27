// The closure's result holds what a method stored in it.
struct D<R> {
    r: Vec<R>,
}
impl<'z> D<&'z str> {
    fn mk(&mut self, p: &'z String) {
        self.r.push(&p[..]);
    }
}
fn f<'a>(o: &'a str) -> Option<D<&'a str>> {
    let l = String::from("zz");
    let r = (|| {
        let mut d = D { r: vec![o] };
        d.mk(&l);
        Some(d)
    })();
    r
}
fn main() {
    println!("{:?}", f("kl").map(|d| d.r));
}
