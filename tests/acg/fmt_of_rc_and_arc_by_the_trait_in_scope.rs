// `x.fmt(f)` of an `Rc<S>` / `Arc<S>`: the Display or Debug in scope (imported, or the trait of the impl the call is
// in), which the Rc's impl forwards to S's. Not Pointer's, whose `fmt` is the Rc's own: it is in scope only where it is
// imported, or in an `impl Pointer`.
use std::cell::RefCell;
use std::fmt;
use std::num::{NonZeroU32, Wrapping};
use std::rc::Rc;
use std::sync::Arc;

struct S;
impl fmt::Display for S {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, "display") }
}
impl fmt::Debug for S {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, "debug") }
}

struct R(Rc<S>);
impl fmt::Display for R {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) }
}
struct A(Arc<S>);
impl fmt::Debug for A {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) }
}
struct L(Rc<S>);
impl fmt::Display for L {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { let r = &self.0; r.fmt(f) }
}
struct Name(Arc<str>);
impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) }
}

// (of a generic wrapper: at the step of `Rc<T>` the trait in scope that `Rc<T>` has by T's bounds, else at the step
// of T the bound's)
struct G<T>(Rc<T>);
impl<T: fmt::Display> fmt::Display for G<T> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) }
}
struct H<T>(Rc<T>);
impl<T: fmt::Debug> fmt::Display for H<T> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) }
}
struct J<T>(Arc<T>);
impl<T> fmt::Debug for J<T> where T: fmt::Display {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) }
}
struct K<T> { inner: Rc<T> }
impl<T: fmt::Debug + fmt::Display> fmt::Debug for K<T> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.inner.fmt(f) }
}
fn via<T: fmt::Debug>(x: &Rc<T>, f: &mut fmt::Formatter) -> fmt::Result { x.fmt(f) }
struct V<T>(Rc<T>);
impl<T: fmt::Debug> fmt::Display for V<T> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { via(&self.0, f) }
}

// (wrappers in the Rc, a trait object, and Option / Vec of Rc)
struct C(Rc<RefCell<Vec<u8>>>);
impl fmt::Debug for C {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) }
}
struct D(Rc<dyn fmt::Display>);
impl fmt::Display for D {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) }
}
struct M(Arc<Vec<i32>>);
impl fmt::Debug for M {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) }
}
struct O(Option<Rc<S>>);
impl fmt::Display for O {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match &self.0 { Some(r) => r.fmt(f), None => f.write_str("none") }
    }
}
struct Q(Vec<Rc<S>>);
impl fmt::Debug for Q {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { for r in &self.0 { r.fmt(f)?; } Ok(()) }
}

// (std's types with radix impls, and a program's with LowerHex and Pointer impls beside Display)
struct WN(Wrapping<u8>);
impl fmt::Display for WN {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) }
}
struct NZ(NonZeroU32);
impl fmt::Debug for NZ {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) }
}
struct T(u32);
impl fmt::Display for T {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, "d{}", self.0) }
}
impl fmt::LowerHex for T {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, "h{:x}", self.0) }
}
impl fmt::Pointer for T {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, "p{}", self.0) }
}
struct TD(T);
impl fmt::Display for TD {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) }
}
struct TX(T);
impl fmt::LowerHex for TX {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) }
}
struct TP(T);
impl fmt::Pointer for TP {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) }
}

// (what stays the pointer's: an `impl Pointer`, `{:p}`, `fmt::Pointer::fmt` named)
struct P(Rc<u8>);
impl fmt::Pointer for P {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.0.fmt(f) }
}
fn named(r: &Rc<u8>, f: &mut fmt::Formatter) -> fmt::Result { fmt::Pointer::fmt(r, f) }
struct N(Rc<u8>);
impl fmt::Display for N {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { named(&self.0, f) }
}

fn main() {
    println!("{} {:?} {} [{}] [{:>5}]", R(Rc::new(S)), A(Arc::new(S)), L(Rc::new(S)), Name(Arc::from("ann")), Name(Arc::from("bo")));
    println!("{} {} {:?} {:?} {} {} {:?}", G(Rc::new(S)), H(Rc::new(S)), J(Arc::new(S)), K { inner: Rc::new(S) }, V(Rc::new(S)), G(Rc::new(5)), J(Arc::new("x")));
    println!("{:?} {} {:?} {} {} {:?}", C(Rc::new(RefCell::new(vec![1, 2]))), D(Rc::new(3.5)), M(Arc::new(vec![4])), O(Some(Rc::new(S))), O(None), Q(vec![Rc::new(S), Rc::new(S)]));
    println!("{} {:?} {} {:x} {:p} {:x} {:p}", WN(Wrapping(200)), NZ(NonZeroU32::new(42).unwrap()), TD(T(26)), TX(T(26)), TP(T(3)), T(26), T(1));
    let r = Rc::new(1u8);
    let p = format!("{:p}", r);
    println!("{} {} {}", format!("{:p}", P(r.clone())) == p, format!("{}", N(r.clone())) == p, p.starts_with("0x"));
}
