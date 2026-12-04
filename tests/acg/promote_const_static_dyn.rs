// A promoted constant whose value names a static or holds a trait object: `&CONST` is static data that points to
// the static and to the vtable, not a copy in the frame.
use std::fmt::{Debug, Display};

static X: u32 = 5;
static WORDS: [&str; 3] = ["a", "bc", "def"];
static NAME: &str = "name";

trait Shape {
    fn area(&self) -> u32;
    fn name(&self) -> String { String::from("shape") }
}
struct Sq(u32);
struct Rect(u32, u32);
impl Shape for Sq {
    fn area(&self) -> u32 { self.0 * self.0 }
    fn name(&self) -> String { format!("sq{}", self.0) }
}
impl Shape for Rect {
    fn area(&self) -> u32 { self.0 * self.1 }
}

struct P { p: &'static u32, n: u32 }
struct W { words: &'static [&'static str], first: &'static [&'static str; 3], name: &'static &'static str }
struct Q { d: &'static dyn Debug, n: u32 }
struct Shapes { a: &'static dyn Shape, b: &'static dyn Shape, show: &'static (dyn Display + Sync) }
struct Mixed { f: fn(u32) -> u32, x: &'static u32, d: &'static dyn Debug, s: &'static str }

fn twice(x: u32) -> u32 { x * 2 }

const CP: P = P { p: &X, n: 1 };
const CW: W = W { words: &WORDS, first: &WORDS, name: &NAME };
const CQ: Q = Q { d: &7u8, n: 2 };
const Q_FROM_STATIC: Q = Q { d: &X, n: 4 };
const CS: Shapes = Shapes { a: &Sq(3), b: &Rect(2, 5), show: &"text" };
const CM: Mixed = Mixed { f: twice, x: &X, d: &(1u8, "t"), s: "s" };
const NEST: (&P, &Q) = (&CP, &CQ);

fn p() -> &'static P { &CP }
fn w() -> &'static W { &CW }
fn q() -> &'static Q { &CQ }
fn q_from_static() -> &'static Q { &Q_FROM_STATIC }
fn q_local() -> &'static Q { &Q { d: &[1u16, 2], n: 3 } }
fn shapes() -> &'static Shapes { &CS }
fn mixed() -> &'static Mixed { &CM }
fn nest() -> &'static (&'static P, &'static Q) { &NEST }

#[inline(never)]
fn clobber() -> u64 {
    let a = [0x1111_1111_1111_1111u64; 32];
    a.iter().fold(0, |s, x| s ^ x.rotate_left(3))
}

fn main() {
    let (p, w, q, ql, s, m, n) = (p(), w(), q(), q_local(), shapes(), mixed(), nest());
    let from_static = q_from_static();
    let c = clobber();
    assert_eq!(format!("{:?}", from_static.d), "5");
    assert_eq!(from_static.n, 4);
    println!("{} {} {}", p.p, p.n, std::ptr::eq(p.p, &X));
    println!("{:?} {:?} {} {}", w.words, w.first, w.name, std::ptr::eq(w.words.as_ptr(), WORDS.as_ptr()));
    println!("{:?} {} {:?} {}", q.d, q.n, ql.d, ql.n);
    println!("{} {} {} {} {}", s.a.area(), s.a.name(), s.b.area(), s.b.name(), s.show);
    println!("{} {} {:?} {}", (m.f)(21), m.x, m.d, m.s);
    println!("{} {:?} {}", n.0.p, n.1.d, c);
    // (the same constant twice is the same static data or not, as rustc leaves open: only its value is compared)
    println!("{}", p.n == self::p().n);
}
