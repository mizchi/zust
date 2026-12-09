// `self.0.fmt(f)` / `self.inner.fmt(f)` of a field whose type in the generic body is a type parameter with a Debug
// (Display) bound: the bound's fmt, whatever else the instance's type implements (#1339; chrono's `Serialize for
// NaiveDateTime` writes through such a wrapper). Before, zustc took the type's Display impl where it had both
use std::fmt;
struct T;
impl fmt::Debug for T { fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str("debug") } }
impl fmt::Display for T { fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str("display") } }
#[derive(Debug)]
struct Der { a: u8 }
impl fmt::Display for Der { fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str("der-display") } }

struct Dbg<'a, D>(&'a D);
impl<D: fmt::Debug> fmt::Display for Dbg<'_, D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { self.0.fmt(f) }
}
struct Dsp<D> { inner: D }
impl<D: fmt::Display> fmt::Debug for Dsp<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { self.inner.fmt(f) }
}
struct WhereDbg<D>(D);
impl<D> fmt::Display for WhereDbg<D> where D: fmt::Debug {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { self.0.fmt(f) }
}
struct Deref<'a, D>(&'a D);
impl<'a, D: fmt::Debug> fmt::Display for Deref<'a, D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { let r = self.0; r.fmt(f)?; (*self.0).fmt(f) }
}
fn free<D: fmt::Debug>(d: &D) -> String { struct H<'a, D>(&'a D); impl<D: fmt::Debug> fmt::Display for H<'_, D> { fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { self.0.fmt(f) } } H(d).to_string() }

fn main() {
    println!("{}", Dbg(&T));
    println!("{:?}", Dsp { inner: T });
    println!("{}", WhereDbg(T));
    println!("{}", Dbg(&"str"));
    println!("{:?}", Dsp { inner: "str" });
    println!("{}", Dbg(&String::from("s")));
    println!("{}", Dbg(&vec![1, 2]));
    println!("{}", Dbg(&3u32));
    println!("{:?}", Dsp { inner: 2.5f64 });
    println!("{}", Dbg(&'c'));
    println!("{:?}", Dsp { inner: 'c' });
    println!("{}", Dbg(&Der { a: 1 }));
    println!("{:?}", Dsp { inner: Der { a: 1 } });
    println!("{}", Deref(&T));
    println!("{}", free(&T));
    println!("{}", Dbg(&Some(T)));
}
