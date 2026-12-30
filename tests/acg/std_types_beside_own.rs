// Impls for the program's types beside std's for its own: an operator's supertrait that names its right side, the
// `IntoIterator`s of a `&` and of a `&mut`, a boxed slice given to an `I: IntoIterator`; and what a conversion shares
use std::any::type_name;
use std::cell::LazyCell;
use std::fmt::Debug;
use std::ops::{Add, Index, Mul};
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

#[derive(Clone, Copy, Debug)]
struct S;
impl Mul<S> for S {
    type Output = u8;
    fn mul(self, _: S) -> u8 {
        1
    }
}
impl Mul<f32> for S {
    type Output = String;
    fn mul(self, o: f32) -> String {
        format!("{:?}", o)
    }
}
impl Mul<u8> for S {
    type Output = S;
    fn mul(self, _: u8) -> S {
        S
    }
}
trait ByFloat: Mul<f32> + Copy {}
trait BySelf: Mul + Copy {}
trait By<X>: Mul<X> + Copy {}
impl ByFloat for S {}
impl BySelf for S {}
impl By<u8> for S {}
impl By<f32> for S {}
trait Named {
    fn name(&self) -> &'static str;
}
impl Named for String {
    fn name(&self) -> &'static str {
        "string"
    }
}
impl Named for u8 {
    fn name(&self) -> &'static str {
        "u8"
    }
}
fn by_float<T: ByFloat>(t: T) -> &'static str
where
    T::Output: Named,
{
    (t * 2.5).name()
}
fn by_self<T: BySelf>(t: T) -> &'static str
where
    T::Output: Named,
{
    (t * t).name()
}
fn by_argument<T: By<f32>>(t: T) -> T::Output {
    t * 1.5
}
fn by_other<T: By<u8>>(t: T) -> String
where
    T::Output: Debug,
{
    format!("{:?}", t * 1)
}
fn next<T: Add<u8> + Copy>(t: T) -> T::Output {
    t + 1
}

#[derive(Debug)]
struct Bag<T>(Vec<T>);
impl<'a, T> IntoIterator for &'a Bag<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
impl<'a, T> IntoIterator for &'a mut Bag<T> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter_mut()
    }
}
struct Wrap<T>(T);
impl<T> Index<usize> for Wrap<T> {
    type Output = T;
    fn index(&self, _: usize) -> &T {
        &self.0
    }
}
fn at<I: Index<usize, Output = u8>>(i: I) -> u8 {
    i[0]
}

fn all<I: IntoIterator>(i: I) -> Vec<I::Item> {
    i.into_iter().collect()
}
fn first<I: IntoIterator + Clone>(i: &I) -> Option<I::Item> {
    i.clone().into_iter().next()
}
struct Stream<I: IntoIterator>(I::IntoIter);

#[allow(warnings)]
fn main() {
    println!("{} {} {} {} {}", by_float(S), by_self(S), by_argument(S), by_other(S), next(3u8));
    println!("{}", at(Wrap(1)) + at([2, 3]) + at(vec![4]));

    let mut a = Bag(vec![String::from("a"), String::from("b")]);
    let r = &mut a;
    for x in r.into_iter() {
        x.push('c');
    }
    (&mut a).into_iter().for_each(|x| x.push('d'));
    IntoIterator::into_iter(&mut a).for_each(|x| x.push('e'));
    let mut v = Vec::new();
    v.extend(&mut a);
    for x in v {
        x.push('f');
    }
    let n: usize = (&a).into_iter().map(|e| e.len()).sum();
    println!("{:?} {}", a, n);

    // a boxed slice is an IntoIterator of its values, a box of an array too
    let slice = || vec![String::from("x"), String::from("y")].into_boxed_slice();
    println!("{:?} {:?} {:?}", all(slice()), all(&slice()), first(&slice()));
    let array = Box::new([1u8, 2]);
    println!("{:?} {:?} {}", all(array.clone()), first(&array), array.clone().into_iter().map(|x| x + 0).sum::<u8>());
    println!("{}", Stream::<Box<[String]>>(slice().into_vec().into_iter()).0.count());

    // the bytes of a shared str are its own
    let s: Rc<str> = "ab".into();
    let (k, p) = (s.clone(), s.as_ptr());
    let b: Rc<[u8]> = s.into();
    println!("{} {}", p == b.as_ptr(), Rc::strong_count(&b));
    drop(k);
    println!("{}", Rc::strong_count(&b));
    let s: Arc<str> = "ab".into();
    let k = s.clone();
    let b: Arc<[u8]> = Arc::from(s);
    println!("{:?} {}", b, Arc::strong_count(&k));
    let pair = <(u8, u8) as From<[u8; 2]>>::from([1, 2]);
    println!("{:?}", pair);

    println!("{}", type_name::<LazyLock<u8, unsafe fn() -> u8>>());
    println!("{}", type_name::<LazyLock<u8, fn() -> u8>>());
    println!("{}", type_name::<LazyLock<u8>>());
    println!("{}", type_name::<LazyCell<u8, unsafe fn() -> u8>>());
}
