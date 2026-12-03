// The default methods of a trait implemented for slices (`impl<T> Tr for [T] {}`), on slices and on arrays, which
// the method lookup unsizes to the slice when the array has no method of the name; and the constants of a blanket
// impl (`impl<T> Tr for T { const C }`), through the trait
trait Count {
    fn count(&self) -> usize;
    fn twice(&self) -> usize {
        self.count() * 2
    }
}
impl<T> Count for [T] {
    fn count(&self) -> usize {
        self.len()
    }
}

trait Total {
    fn total(&self) -> i64;
    fn describe(&self) -> String {
        format!("total {}", self.total())
    }
}
impl Total for [i64] {
    fn total(&self) -> i64 {
        self.iter().sum()
    }
}

trait Reset {
    fn reset_first(&mut self);
}
impl<T: Default> Reset for [T] {
    fn reset_first(&mut self) {
        if let Some(x) = self.first_mut() {
            *x = T::default();
        }
    }
}

// (a trait whose where clause is higher-ranked, as tests/ui's higher-ranked/trait-bounds/assoc-type-projection-method.rs)
trait Collection
where
    for<'a> &'a Self: IntoIterator,
{
    fn my_iter(&self) -> <&Self as IntoIterator>::IntoIter {
        self.into_iter()
    }
}
impl<T> Collection for [T] {}

trait Limit {
    const LIMIT: u32;
}
impl<T> Limit for T {
    const LIMIT: u32 = 22;
}
fn limit<T: Limit>() -> u32 {
    T::LIMIT + <T as Limit>::LIMIT
}

// (two blanket impls' constants of one name: of two traits, one with a default, and of one trait with other arguments;
// a value whose string literal says `Self`)
trait Alpha {
    const K: u32;
}
trait Beta {
    const K: u32 = 99;
}
impl<T> Alpha for T {
    const K: u32 = 1;
}
impl<T> Beta for T {
    const K: u32 = 2;
}
trait Pick<X> {
    const P: u32;
}
impl<T> Pick<u8> for T {
    const P: u32 = 8;
}
impl<T> Pick<u16> for T {
    const P: u32 = 16;
}
trait Pick2<A, B> {
    const Q: u32;
}
impl<T> Pick2<T, u8> for T {
    const Q: u32 = 28;
}
trait PickN<A, const N: usize> {
    const QN: u32;
}
impl<T> PickN<T, 3> for T {
    const QN: u32 = 3;
}
type Byte = u8;
trait PickD<A, B = u8> {
    const QD: u32;
}
impl<T> PickD<T, u8> for T {
    const QD: u32 = 5;
}
trait Named {
    const NAME: &'static str;
}
impl<T> Named for T {
    const NAME: &'static str = "Self";
}

struct W {
    a: [i64; 3],
}

trait Width<T> {
    fn width(&self) -> usize { std::mem::size_of::<T>() }
}

impl Width<u16> for [u8; 4] {}
impl Width<u32> for [u8; 8] {}
impl Width<u64> for [i32] {}

fn default_byte_array<const N: usize>() -> [u8; N]
where
    [u8; N]: Default,
{
    Default::default()
}

fn main() {
    let first = default_byte_array();
    let _: [_; 4] = first;
    assert_eq!(Width::width(&first), 2);
    let second = default_byte_array();
    assert_eq!(Width::width(&second), 4);
    let _: [_; 8] = second;
    let storage: &[i32] = &[0, 1, 2];
    assert_eq!(Width::width(storage), 8);

    let s: &[u8] = &[1, 2, 3];
    println!("{} {}", s.count(), s.twice());
    let a = [4i64, 5, 6];
    println!("{} {} {}", a.count(), a.twice(), a.describe());
    let r = &a;
    println!("{}", r.total());
    let w = W { a: [7, 8, 9] };
    println!("{}", w.a.describe());
    let mut m = [10i64, 11];
    m.reset_first();
    println!("{:?}", m);
    let v = [0usize, 1, 2];
    let mut n = 0;
    for x in v.my_iter() {
        n += x;
    }
    println!("{n}");
    println!("{} {} {}", <() as Limit>::LIMIT, u8::LIMIT, limit::<i8>());
    println!("{} {} {} {} {}", <u8 as Alpha>::K, <u8 as Beta>::K, <() as Pick<u16>>::P, <() as Pick<u8>>::P, <u8 as Named>::NAME);
    println!("{}", <() as Pick2<(), u8>>::Q);
    println!("{} {} {}", <() as PickN<(), 3>>::QN, <() as Pick2<(), Byte>>::Q, <() as PickD<()>>::QD);
}
