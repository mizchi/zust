// A field that needs drop moved out of a box an expression makes (`Box::from_raw(p)._object`, anyhow's
// object_reallocate_boxed): the box is freed, the moved field is not dropped with it
struct D(&'static str, Box<u32>);
impl Drop for D { fn drop(&mut self) { println!("drop {} {}", self.0, self.1); } }
struct Imp<E> { _vt: u32, _object: E }
fn mk(s: &'static str) -> Box<Imp<D>> { Box::new(Imp { _vt: 1, _object: D(s, Box::new(3)) }) }
fn from_raw(p: *mut Imp<D>) -> D { unsafe { Box::from_raw(p)._object } }
fn named(p: *mut Imp<D>) -> D { let b = unsafe { Box::from_raw(p) }; b._object }
fn tail() -> D { mk("tail")._object }
fn main() {
    let a = mk("let")._object;
    println!("got {}", a.0);
    let b = tail();
    println!("got {}", b.0);
    let c = from_raw(Box::into_raw(mk("raw")));
    println!("got {}", c.0);
    let d = named(Box::into_raw(mk("named")));
    println!("got {}", d.0);
}
