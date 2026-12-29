// `Mul` is `Mul<Self>`: which impl gives `<V as Mul>::Output`, `T::Output` and `<V as Mul>::mul` where a type has several,
// whatever their order
use std::marker::PhantomData;
use std::ops::{Add, Mul, Shl, Sub};

#[derive(Clone, Copy, Debug, PartialEq)]
struct V {
    x: f32,
    y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct M(f32);

// (the scaling first, then the dot product)
impl Mul<f32> for V {
    type Output = V;
    fn mul(self, k: f32) -> V {
        V { x: self.x * k, y: self.y * k }
    }
}
impl Mul for V {
    type Output = f32;
    fn mul(self, o: V) -> f32 {
        self.x * o.x + self.y * o.y
    }
}
impl Mul<V> for f32 {
    type Output = V;
    fn mul(self, v: V) -> V {
        v * self
    }
}
// (and the other way round)
impl Mul for M {
    type Output = M;
    fn mul(self, o: M) -> M {
        M(self.0 * o.0)
    }
}
impl Mul<V> for M {
    type Output = V;
    fn mul(self, v: V) -> V {
        V { x: self.0 * v.x, y: v.y }
    }
}
impl<'a> Mul<&'a M> for M {
    type Output = u8;
    fn mul(self, o: &'a M) -> u8 {
        (self.0 + o.0) as u8
    }
}

fn square<T: Mul + Copy>(t: T) -> T::Output {
    t * t
}

fn dot<T: Mul>(a: T, b: T) -> <T as Mul>::Output {
    a * b
}

fn scale<T>(v: T, k: f32) -> <f32 as Mul<T>>::Output
where
    f32: Mul<T>,
{
    k * v
}

struct Pair<T: Mul> {
    product: T::Output,
}

fn pair<T: Mul>(a: T, b: T) -> Pair<T> {
    Pair { product: a * b }
}

fn paths(v: V, m: M) {
    let a: <V as Mul>::Output = v * v;
    let b: <V as Mul<f32>>::Output = v * 2.0;
    let c: <f32 as Mul>::Output = 2.0 * 3.5;
    let d: <f32 as Mul<V>>::Output = 2.0 * v;
    let e: <M as Mul>::Output = m * m;
    println!("{} {:?} {} {:?} {:?}", a, b, c, d, e);

    let dots = <V as Mul>::mul;
    let scales = <V as Mul<f32>>::mul;
    println!("{} {:?}", dots(v, v), scales(v, 3.0));
    let r = <V as Mul>::mul(v, V { x: 0.5, y: 0.0 });
    println!("{:.1} {}", r, r.to_string().len());
    println!("{:?} {:?}", <M as Mul>::mul(m, m), <M as Mul<&M>>::mul(m, &m));
    let f: fn(M, V) -> V = <M as Mul<V>>::mul;
    println!("{:?}", f(m, v));
    println!("{:?}", vec![(v, v), (v, V { x: 1.0, y: 1.0 })].into_iter().map(|(a, b)| dots(a, b)).collect::<Vec<_>>());
}

// (the program's own trait of that form)
trait Glue<Rhs = Self> {
    type Out;
    fn glue(self, r: Rhs) -> Self::Out;
}
impl Glue<u8> for char {
    type Out = String;
    fn glue(self, r: u8) -> String {
        format!("{}{}", self, r)
    }
}
impl Glue for char {
    type Out = (char, char);
    fn glue(self, r: char) -> (char, char) {
        (self, r)
    }
}

fn twice<T: Glue + Clone>(t: T) -> T::Out {
    t.clone().glue(t)
}

fn own() {
    let a: <char as Glue>::Out = 'a'.glue('b');
    let b: <char as Glue<u8>>::Out = 'a'.glue(7);
    let j = <char as Glue>::glue;
    let k = <char as Glue<u8>>::glue;
    println!("{:?} {} {:?} {:?} {}", a, b, twice('z'), j('x', 'y'), k('n', 1));
}

// (numbers as types: the square of one is by the impl for itself, not by the first)
#[derive(Clone, Copy)]
struct Zero;
#[derive(Clone, Copy)]
struct Next<N>(PhantomData<N>);

trait Count {
    const N: u32;
}
impl Count for Zero {
    const N: u32 = 0;
}
impl<N: Count> Count for Next<N> {
    const N: u32 = N::N + 1;
}
impl<N> Add<N> for Zero {
    type Output = N;
    fn add(self, n: N) -> N {
        n
    }
}
impl<N, K: Add<N>> Add<N> for Next<K> {
    type Output = Next<<K as Add<N>>::Output>;
    fn add(self, _: N) -> Self::Output {
        Next(PhantomData)
    }
}
impl<N> Mul<N> for Zero {
    type Output = Zero;
    fn mul(self, _: N) -> Zero {
        Zero
    }
}
impl Mul<Zero> for Next<Zero> {
    type Output = Zero;
    fn mul(self, _: Zero) -> Zero {
        Zero
    }
}
impl<K> Mul<Next<K>> for Next<Zero> {
    type Output = Next<K>;
    fn mul(self, n: Next<K>) -> Next<K> {
        n
    }
}
impl<N, K> Mul<N> for Next<Next<K>>
where
    Next<K>: Mul<N>,
    N: Add<<Next<K> as Mul<N>>::Output>,
{
    type Output = <N as Add<<Next<K> as Mul<N>>::Output>>::Output;
    fn mul(self, _: N) -> Self::Output {
        panic!("a type's product only")
    }
}
type Square<X> = <X as Mul>::Output;
type Two = Next<Next<Zero>>;

fn count<C: Count>() -> u32 {
    C::N
}

// (an operator whose right side has no default)
impl Shl<u8> for M {
    type Output = u8;
    fn shl(self, n: u8) -> u8 {
        self.0 as u8 + n
    }
}
impl Shl<M> for M {
    type Output = M;
    fn shl(self, n: M) -> M {
        n
    }
}

// (the program's only impl of an operator is for a number, beside std's own)
impl Sub<V> for f64 {
    type Output = V;
    fn sub(self, v: V) -> V {
        V { x: self as f32 - v.x, y: self as f32 - v.y }
    }
}

fn less<T: Sub + Copy>(a: T, b: &[T]) -> Vec<T::Output> {
    b.iter().map(|&x| a - x).collect()
}

fn down<T>(k: f64, t: T) -> <f64 as Sub<T>>::Output
where
    f64: Sub<T>,
{
    k - t
}

fn main() {
    let v = V { x: 1.0, y: 2.0 };
    let m = M(3.0);
    println!("{} {:?} {}", square(v), square(m), square(1.5f32));
    println!("{} {:?} {}", dot(v, V { x: 3.0, y: 5.0 }), dot(m, M(2.0)), dot(2.0f32, 4.0));
    println!("{:?} {}", scale(v, 3.0), scale(2.0f32, 4.0));
    println!("{} {:?} {}", pair(v, v).product, pair(m, m).product, pair(2u8, 3).product);
    paths(v, m);
    own();
    println!("{} {} {}", count::<Square<Two>>(), count::<Square<Next<Two>>>(), count::<Square<Next<Zero>>>());
    let s: <M as Shl<u8>>::Output = m << 1;
    let g = <M as Shl<M>>::shl;
    println!("{} {:?}", s, g(m, M(9.0)));
    let d: <f64 as Sub>::Output = 5.0 - 1.5;
    println!("{} {:?} {:?} {:?} {:?}", d, less(2.0f64, &[0.5, 1.0]), less(7u8, &[2]), down(4.0, v), down(4.0, 1.5));
}
