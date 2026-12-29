// A constant that a trait gives a type, read where its value is made at build time: a static, a promoted borrow. Also the
// trait's default, which reads another of Self's, and `f32` arithmetic, rounded at each step.
#![allow(dead_code)]

#[derive(Debug, Clone, Copy, PartialEq)]
struct P {
    a: u8,
    b: [u16; 2],
}

trait Tr<X> {
    const C: P;
    const D: u8 = Self::C.a * 2;
    const L: usize = Self::C.b.len() + Self::C.b[1] as usize;
}

trait Un {
    const O: Option<u8>;
    const S: bool = Self::O.is_some();
    const N: bool = Self::O.is_none();
    const F: f32;
    const G: f32 = Self::F * 7.95 + 1.0;
    const H: f64 = Self::F as f64 * 2.0;
    const T: (u8, &'static str);
    const U: &'static str = Self::T.1;
}

struct S;
struct E;
struct W<T>(T);

impl Tr<u8> for S {
    const C: P = P { a: 1, b: [2, 3] };
}
impl Tr<bool> for S {
    const C: P = P { a: 4, b: [5, 6] };
}
impl Tr<u8> for (u8, S) {
    const C: P = P { a: 7, b: [8, 9] };
}
impl<X, T: Tr<X>> Tr<X> for W<T> {
    const C: P = P { a: <T as Tr<X>>::C.a + 10, b: <T as Tr<X>>::C.b };
}

impl Un for S {
    const O: Option<u8> = Some(3);
    const F: f32 = 6.23;
    const T: (u8, &'static str) = (1, "s");
}
impl Un for E {
    const O: Option<u8> = None;
    const F: f32 = 7.41;
    const T: (u8, &'static str) = (2, "e");
}
impl Un for [E; 2] {
    const O: Option<u8> = None;
    const F: f32 = 0.1;
    const T: (u8, &'static str) = (3, "a");
}

static A: P = <S as Tr<u8>>::C;
static B: P = <S as Tr<bool>>::C;
static C: P = <(u8, S) as Tr<u8>>::C;
static D: P = <W<S> as Tr<bool>>::C;
static AD: u8 = <S as Tr<u8>>::D;
static BD: u8 = <S as Tr<bool>>::D;
static CD: u8 = <(u8, S) as Tr<u8>>::D;
static DD: u8 = <W<W<S>> as Tr<bool>>::D;
static LL: [usize; 2] = [<S as Tr<u8>>::L, <W<S> as Tr<bool>>::L];
static SN: [bool; 6] = [S::S, S::N, E::S, E::N, <[E; 2]>::S, <[E; 2] as Un>::N];
static FS: [f32; 3] = [S::G, E::G, <[E; 2]>::G];
static FD: [f64; 3] = [S::H, <E as Un>::H, <[E; 2] as Un>::H];
static US: [&str; 3] = [S::U, <E as Un>::U, <[E; 2]>::U];

const X: f32 = 6.23;
const Y: f32 = 7.41;
static XY: f32 = X * Y * 7.95;
static XD: f64 = (X / Y - 0.1) as f64;

// (a result's type by an alias, what an `Option` holds, `Self` in a string)
type Single = f32;
type Double = f64;
const fn single() -> Single {
    16777217.0
}
const fn double() -> Double {
    1.5
}
static SD: f64 = single() as f64;
static DD2: f64 = double() as f64;
static DS: f32 = double() as f32;
const fn two() -> u8 {
    2
}
const OP: (Option<u8>, Option<&str>) = (Some(two()), None);
static OS: bool = OP.0.is_some();
static ON: bool = OP.1.is_none();
static OV: bool = Some(two() - 2).is_some();
struct L {
    a: [u8; "Self as ".len()],
    b: [u8; Self::N * b"Self::".len()],
}
impl L {
    const N: usize = 2;
}

fn c<T: Tr<X>, X>() -> &'static P {
    &<T as Tr<X>>::C
}
fn d<T: Tr<X>, X>() -> &'static u8 {
    &T::D
}
fn s<T: Un>() -> (&'static bool, &'static Option<u8>, &'static f32, &'static f64) {
    (&T::S, &T::O, &T::G, &<T as Un>::H)
}

fn main() {
    println!("{:?} {:?} {:?} {:?}", A, B, C, D);
    println!("{} {} {} {} {:?}", AD, BD, CD, DD, LL);
    println!("{:?} {:?} {:?} {:?}", SN, FS, FD, US);
    let (x, y) = (X, Y);
    println!("{:?} {:?} {}", XY, XD, XY == x * y * 7.95 && XD == (x / y - 0.1) as f64);
    println!("{:?} {:?} {:?}", c::<S, u8>(), c::<S, bool>(), c::<W<(u8, S)>, u8>());
    println!("{} {} {}", d::<S, u8>(), d::<S, bool>(), d::<W<(u8, S)>, u8>());
    println!("{:?} {:?} {:?}", s::<S>(), s::<E>(), s::<[E; 2]>());
    println!("{:?} {:?} {:?} {:?}", SD, DD2, DS, [OS, ON, OV]);
    let l = L { a: [0; 8], b: [0; 12] };
    println!("{} {}", l.a.len(), l.b.len());
}
