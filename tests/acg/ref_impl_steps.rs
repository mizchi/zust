// The probe's steps for methods of impls for references: a receiver under more references than the impl's self type
// is derefed to it, the receiver type's own method comes first at its step, and an integer literal takes the type a
// where clause on a reference to it picks
struct S;
impl S {
    fn f(&self) -> u32 {
        1
    }
}
trait T {
    fn f(&self) -> u32;
    fn g(self) -> u32;
}
impl<'a> T for &'a S {
    fn f(&self) -> u32 {
        2
    }
    fn g(self) -> u32 {
        3
    }
}
trait Len {
    fn len10(&self) -> usize;
}
impl<'a> Len for &'a str {
    fn len10(&self) -> usize {
        self.len() * 10
    }
}
trait Get {
    fn get(&self) -> u32;
}
impl<'a> Get for &'a mut u32 {
    fn get(&self) -> u32 {
        **self
    }
}
impl<'a> Get for &'a u64 {
    fn get(&self) -> u32 {
        **self as u32 + 100
    }
}
trait Bar<'a> {
    fn bar(&self) -> u32;
}
impl<'a, 'b> Bar<'b> for &'a u16 {
    fn bar(&self) -> u32 {
        **self as u32 * 2
    }
}
fn twice<X>(x: &X) -> u32
where
    for<'a, 'b> &'a X: Bar<'b>,
{
    (&x).bar() + x.bar()
}
fn main() {
    let v = S;
    let x = &v;
    println!("{} {} {} {}", (&x).f(), x.f(), (&x).g(), x.g());
    let y = &&v;
    println!("{} {}", y.f(), (*y).f());
    let s: &str = "abc";
    let r = &s;
    let rr = &r;
    println!("{} {} {}", s.len10(), r.len10(), rr.len10());
    let mut n = 4u32;
    let m = &mut n;
    println!("{} {}", (&m).get(), m.get());
    let w = 5u64;
    let wr = &w;
    println!("{} {}", (&wr).get(), wr.get());
    let k = 21;
    println!("{}", twice(&k));
}
