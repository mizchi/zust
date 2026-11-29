// Methods of generic supertraits through a trait object: each takes the arguments its supertrait is written with
// (`trait One: Get<u64>`), through a higher-ranked supertrait (`trait Bar: for<'a> Foo<&'a ()>`), a supertrait
// of a supertrait, and one that names the trait's own parameters (`trait Pick<X, Y>: Get<Y>` through
// `dyn Pick<u16, u8>`); an integer literal passed to one is of the type the supertrait gives. Of two impls of a
// generic trait for one type, `impl Get<u64> for S` overriding `get` and `impl Get<u8> for S` not, a call of
// `Get<u8>`'s (through an object or a qualified path) is the trait's default
trait Get<T> {
    fn get(&self, t: T) -> T {
        t
    }
    fn size(&self) -> usize {
        std::mem::size_of::<T>()
    }
}
struct S;
impl Get<u64> for S {
    fn get(&self, t: u64) -> u64 {
        t + 1
    }
}
impl Get<u8> for S {}
trait One: Get<u64> {
    fn one(&self) -> u8 {
        1
    }
}
impl One for S {}
trait Two: One {}
impl Two for S {}
trait Pick<X, Y>: Get<Y> {}
impl Pick<u16, u8> for S {}

trait Foo<T> {
    fn print<'a>(&'a self) -> &'static str
    where
        T: 'a,
    {
        "foo"
    }
}
impl<'a> Foo<&'a ()> for () {}
trait Bar: for<'a> Foo<&'a ()> {}
impl Bar for () {}

fn main() {
    let o: &dyn One = &S;
    let big = 5000000000;
    println!("{} {} {}", o.get(big), o.size(), o.one());
    let t: Box<dyn Two> = Box::new(S);
    println!("{} {}", t.get(41), t.size());
    let p: &dyn Pick<u16, u8> = &S;
    println!("{} {}", p.get(200), p.size());
    println!("{}", (&() as &dyn Bar).print());
    let g8: &dyn Get<u8> = &S;
    let g64: &dyn Get<u64> = &S;
    println!("{} {}", g8.get(200), g64.get(200));
    println!("{} {} {}", <S as Get<u8>>::get(&S, 200), <S as Get<u64>>::get(&S, 200), <S as Get<u8>>::size(&S));
}
