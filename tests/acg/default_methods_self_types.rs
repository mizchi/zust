// Which type is Self in a trait's default method, and which impl tells the trait's arguments, where the trait is
// implemented for a String and a str, for a type and a reference to it, for arrays, slices and a program's generic type.
use std::rc::Rc;

fn name<T: ?Sized>() -> String {
    std::any::type_name::<T>().replace("alloc::string::", "").replace("alloc::vec::", "")
}

trait Nt {
    fn own(&self) -> u8;
    fn by_ref(&self) -> (u8, String) { (self.own(), name::<Self>()) }
    fn by_value(self) -> (u8, String) where Self: Sized { (self.own() + 100, name::<Self>()) }
}
impl Nt for String { fn own(&self) -> u8 { 1 } }
impl Nt for &'static str { fn own(&self) -> u8 { 2 } }
impl Nt for u8 { fn own(&self) -> u8 { 3 } }
impl Nt for &u8 { fn own(&self) -> u8 { 4 } }
impl Nt for &[u16] { fn own(&self) -> u8 { 5 } }
impl Nt for [u16; 2] { fn own(&self) -> u8 { 6 } }
impl<T: Nt> Nt for Vec<T> { fn own(&self) -> u8 { 50 + self[0].own() } }

trait Un {
    fn own(&self) -> u8;
    fn by_ref(&self) -> (u8, String) { (self.own(), name::<Self>()) }
}
impl Un for String { fn own(&self) -> u8 { 1 } }
impl Un for str { fn own(&self) -> u8 { 2 } }

trait Src<T> {
    fn one(&self) -> T;
    fn pair(&self) -> (u8, T) { (1, self.one()) }
    fn all(&self) -> Vec<T> { vec![self.one(), self.one()] }
    fn of(&self, t: T) -> Option<T> { Some(t) }
    fn by(self) -> Vec<T> where Self: Sized { vec![self.one()] }
}
#[derive(Clone, Copy)]
struct Q(u8);
impl Src<u16> for Q { fn one(&self) -> u16 { self.0 as u16 + 300 } }
struct W<X>(X);
impl<X: Clone> Src<Option<X>> for W<X> { fn one(&self) -> Option<X> { Some(self.0.clone()) } }
impl Src<bool> for String { fn one(&self) -> bool { self.is_empty() } }
impl Src<i8> for &'static str { fn one(&self) -> i8 { self.len() as i8 - 9 } }
impl Src<char> for u8 { fn one(&self) -> char { *self as char } }
impl Src<i64> for &u8 { fn one(&self) -> i64 { -(**self as i64) } }
impl<T: Copy, const N: usize> Src<T> for [T; N] { fn one(&self) -> T { self[N - 1] } }
impl<T: Clone> Src<T> for Vec<T> { fn one(&self) -> T { self[0].clone() } }

trait Tell<T> { fn tell(&self, t: T) -> String; }
impl Tell<bool> for [u8; 2] { fn tell(&self, t: bool) -> String { format!("{} {t}", name::<Self>()) } }

fn given<T, U: Src<T>>(u: U) -> T { u.one() }
fn told<U: Tell<bool>>(u: U) -> String { u.tell(true) }
fn size<T>(_: &T) -> usize { std::mem::size_of::<T>() }

fn main() {
    let s = String::from("s");
    println!("{:?} {:?} {:?} {:?}", s.by_ref_nt(), Nt::by_ref(&s), Nt::by_ref(&"a"), Nt::by_value(s.clone()));
    println!("{:?} {:?} {:?}", Un::by_ref(&s), Un::by_ref("a"), Un::by_ref(s.as_str()));
    println!("{:?} {:?}", Rc::new(s.clone()).by_ref_nt(), Box::new(s.clone()).by_ref_nt());
    let n = 7u8;
    let r = &n;
    println!("{:?} {:?} {:?} {:?}", Nt::by_ref(&n), Nt::by_ref(&r), r.by_value_nt(), n.by_value_nt());
    println!("{:?} {:?}", Nt::by_ref(&[1u16, 2]), Nt::by_ref(&&[1u16, 2][..]));
    println!("{:?} {:?}", Nt::by_ref(&vec![1u8]), Nt::by_value(vec![String::new()]));

    let f = || Q(1).all();
    println!("{:?} {}", f(), size(&f()[0]));
    let f = || W("a").pair();
    println!("{:?}", f());
    let f = || (s.pair(), "abc".pair(), n.pair(), (&r).pair());
    println!("{:?}", f());
    println!("{:?} {:?}", Some(n).map(|n| n.by()), Some(&n).map(|n| n.by()));
    println!("{:?} {:?}", Rc::new(Q(2)).all(), Box::new(W(1.5f32)).all());
    println!("{:?} {:?}", Q(1).of(3).map(|n| size(&n)), vec![W('a')].iter().map(|w| w.all()).collect::<Vec<_>>());

    let a = [1, 2];
    println!("{:?} {}", a.of(3u64), size(&a[0]));
    let a = [1, 2];
    let g: u16 = given(a);
    println!("{g} {}", size(&a[1]));
    let v = vec![5, 6];
    println!("{:?} {}", v.of(3i8), size(&v[0]));
    println!("{} {}", told([1, 2]), [3, 4].tell(false));
}

// The receivers of method calls, where Nt and Un give the same names
trait Calls { fn by_ref_nt(&self) -> (u8, String); }
impl Calls for String { fn by_ref_nt(&self) -> (u8, String) { receivers::text(self) } }
trait Values { fn by_value_nt(self) -> (u8, String); }
impl Values for u8 { fn by_value_nt(self) -> (u8, String) { receivers::number(self) } }
impl Values for &u8 { fn by_value_nt(self) -> (u8, String) { receivers::reference(self) } }
mod receivers {
    use super::Nt;
    pub fn text(s: &String) -> (u8, String) { let f = || s.by_ref(); let (n, t) = f(); (n + s.by_ref().0, t) }
    pub fn number(n: u8) -> (u8, String) { let f = || n.by_value(); let (m, t) = f(); (m + n.by_ref().0, t) }
    pub fn reference(n: &u8) -> (u8, String) { let f = || n.by_value(); let (m, t) = f(); (m + (&n).by_ref().0, t) }
}
