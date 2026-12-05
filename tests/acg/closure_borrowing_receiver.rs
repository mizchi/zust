// Uses in a closure that only borrow the capture leave the variable usable after the closure: a method of an impl
// for a reference to the type, a default method by `&self`, a method the type derefs to; beside captures the same
// closure does give away.
use std::ops::Deref;
struct S(Vec<u32>);
impl<'a> IntoIterator for &'a S {
    type Item = &'a u32;
    type IntoIter = std::slice::Iter<'a, u32>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
struct W(String);
impl Deref for W {
    type Target = String;
    fn deref(&self) -> &String {
        &self.0
    }
}
trait Len2: Sized {
    fn into_len(self) -> usize;
}
impl<T: AsRef<[u8]>> Len2 for T {
    fn into_len(self) -> usize {
        self.as_ref().len()
    }
}
trait Named {
    fn name(&self) -> String;
    fn shout(&self) -> String {
        self.name().to_uppercase()
    }
}
impl Named for S {
    fn name(&self) -> String {
        format!("s{}", self.0.len())
    }
}
fn run<R>(f: impl FnOnce() -> R) -> R {
    f()
}
fn main() {
    let s = S(vec![1, 2, 3]);
    let n = run(|| s.into_iter().sum::<u32>());
    println!("{n} {}", s.0.len());
    println!("{} {}", run(|| s.shout()), s.name());
    let w = W("abc".to_string());
    println!("{} {}", run(|| w.len()), w.0);
    let st = String::from("xyz");
    println!("{} {st}", run(|| st.len()));
    println!("{}", run(|| st.into_len()));
    let mut v = vec![1u8];
    let mut total = 0usize;
    let extra = vec![2u8, 3];
    run(|| {
        v.extend(extra);
        total += v.len();
    });
    println!("{v:?} {total}");
    let mut slot: Option<String> = None;
    let val = String::from("val");
    let mut set = || slot = Some(val);
    set();
    println!("{slot:?}");
}
