// A type alias that names a lifetime twice, or its lifetimes in another order.
#[derive(Clone, Copy)]
struct Es<'a, E>(&'a u8, E);
#[derive(Clone, Copy)]
struct Rr<R, T>(R, T);
struct Pp<'a, 'b>(&'a u8, &'b u8);
type Rd<'a> = Rr<Es<'a, u8>, &'a u16>;
type Sw<'a, 'b> = Pp<'b, 'a>;
fn a<'a>(x: Rd<'a>) -> &'a u16 {
    x.1
}
fn b<'a>(x: Rd<'a>) -> &'a u8 {
    x.0 .0
}
fn c<'a, 'b>(x: Sw<'a, 'b>) -> (&'a u8, &'b u8) {
    (x.1, x.0)
}
fn d(x: Rd) -> u16 {
    *x.1 + *x.0 .0 as u16
}
fn e<'a>(x: &Rd<'a>) -> Rd<'a> {
    *x
}
fn f(x: &u8) -> Sw<'_, '_> {
    Pp(x, x)
}
fn g<'a>(p: &'a u8, q: &'a u16) -> Rd<'a> {
    Rr(Es(p, 1), q)
}
struct St<'a> {
    r: Rd<'a>,
    v: Vec<Rd<'a>>,
}
impl<'a> St<'a> {
    fn push(&mut self, x: Rd<'a>) {
        self.v.push(x);
        self.r = x;
    }
    fn first(&self) -> Option<&Rd<'a>> {
        self.v.first()
    }
    fn own(&self) -> Rd<'a> {
        self.r
    }
}
fn main() {
    let (p, q) = (1u8, 2u16);
    let r = g(&p, &q);
    let mut s = St { r, v: vec![] };
    s.push(r);
    println!(
        "{} {} {:?} {} {} {}",
        a(r),
        b(r),
        c(Pp(&p, &p)),
        d(e(&r)),
        f(&p).0,
        s.first().unwrap().1
    );
    let o = {
        let t = St { r, v: vec![] };
        t.own()
    };
    println!("{}", o.1);
}
