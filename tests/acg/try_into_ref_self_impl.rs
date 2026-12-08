// `x.try_into()` by an impl of TryFrom for a reference (`impl<'a> TryFrom<&'a mut V> for &'a mut S`,
// schemars' `TryFrom<&mut Value> for &mut Schema`), its fn named `__ref_try_from`: the target from the expected
// `Result<U, E>` (also inside a closure, `i.try_into().ok()`)
use std::convert::TryFrom;
struct V(i32);
struct S(i32);
impl<'a> TryFrom<&'a mut V> for &'a mut S {
    type Error = ();
    fn try_from(v: &'a mut V) -> Result<&'a mut S, ()> { if v.0 > 0 { Ok(unsafe { &mut *(v as *mut V as *mut S) }) } else { Err(()) } }
}
impl TryFrom<V> for S {
    type Error = ();
    fn try_from(v: V) -> Result<S, ()> { Ok(S(v.0)) }
}
fn f(s: &mut S) { s.0 += 1; }
fn main() {
    let mut v = Some(V(3));
    if let Some(s) = v.as_mut().and_then(|i| i.try_into().ok()) { f(s); }
    println!("{}", v.unwrap().0);
    let w = V(5);
    let r: Result<S, ()> = w.try_into();
    println!("{}", r.ok().unwrap().0);
}
