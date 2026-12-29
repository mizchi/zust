// `push(&mut self, h: &'c H<R>) -> Option<R>`: the result keeps no borrow of `h`, `self` does.
struct H<R> {
    r: R,
}
struct C<'c, R> {
    v: Vec<&'c H<R>>,
}
impl<'c, R> C<'c, R> {
    fn push(&mut self, h: &'c H<R>) -> Option<R> {
        self.v.push(h);
        None
    }
}
struct W<R>(H<R>);
impl<R> W<R> {
    fn get(&self) -> &H<R> {
        &self.0
    }
}
fn main() {
    let s = String::from("k");
    let mut a = W(H { r: &s[..] });
    let mut c = C { v: vec![] };
    let g = c.push(a.get());
    a.0 = H { r: "b" };
    println!("{} {} {g:?}", c.v[0].r, a.0.r);
}
